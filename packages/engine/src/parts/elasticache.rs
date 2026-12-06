//! ElastiCache（キャッシュ）。VPC の中でしか動かない。サブネットに置かれるまで出ない。
//!
//! 項目「サイズ」がノードの大きさなので、ノードを自分で持つ種類にする（サーバーレスにはサイズがない）。
//! - Valkey・Redis OSS：`{id}` が `AWS::ElastiCache::ReplicationGroup`（ノード 1 つ）。
//!   保存時の暗号化は、この種類でしか設定できない（`CacheCluster` にはない）
//! - Memcached：`{id}` が `AWS::ElastiCache::CacheCluster`（ノード 1 つ）。保存時の暗号化はない
//! - どちらも `{id}SubnetGroup`・`{id}SecurityGroup` を出す
//!
//! 接続先の属性は種類で違う（`endpoint` で引ける）。
//! サブネットグループは、サブネットが 1 つでも作れる。ノードは 1 つなので、置かれたサブネットのゾーンに作る。
//! 認証（AUTH のトークン、ユーザー）は付けない。届くのは、線でつないだ相手だけ（セキュリティグループ）。

use super::Part;
use crate::ir::{Group, Resource, Val, att, list, map, r, s, zone};
use crate::model::Node;
use crate::network;
use crate::wire::{Ctx, Out, Wire};

pub struct Def;

const CLASS: &str = "cache.t4g.micro";

/// エンジンが Memcached か。Memcached のとき、`{id}` は `AWS::ElastiCache::CacheCluster` になる。
pub fn is_memcached(n: &Node) -> bool {
    engine(n) == "memcached"
}

/// 接続を受けるポート。
pub fn port(n: &Node) -> i64 {
    if is_memcached(n) { 11211 } else { 6379 }
}

/// 接続先（アドレス、ポート）。`lid` はキャッシュの論理 ID。
pub fn endpoint(n: &Node, lid: &str) -> (Val, Val) {
    let at = if is_memcached(n) {
        "ConfigurationEndpoint"
    } else {
        "PrimaryEndPoint"
    };
    (
        att(lid, &format!("{at}.Address")),
        att(lid, &format!("{at}.Port")),
    )
}

/// 項目「エンジン」を、CloudFormation の名前にする。知らない値は Valkey。
fn engine(n: &Node) -> &'static str {
    match n.text("engine") {
        Some("Redis OSS") => "redis",
        Some("Memcached") => "memcached",
        _ => "valkey",
    }
}

/// 項目「サイズ」。形が違う値は初期値にし、もとの値を一緒に返す。
fn class(n: &Node) -> (String, Option<String>) {
    let raw = n.text("class").map(str::trim).unwrap_or("");
    if raw.is_empty() {
        (CLASS.to_string(), None)
    } else if !raw.starts_with("cache.") || raw.split('.').count() != 3 {
        (CLASS.to_string(), Some(raw.to_string()))
    } else {
        (raw.to_string(), None)
    }
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Cache")
    }

    fn emits(&self, cx: &Ctx, n: &Node) -> bool {
        network::place(cx, n).is_some()
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let Some(here) = network::place(cx, n) else {
            return network::notice_unplaced(cx, n, out);
        };
        let (id, title) = (cx.lid(&n.id), cx.title(&n.id));
        let (class, replaced) = class(n);
        let group_id = format!("{id}SubnetGroup");

        let comment = if cx.en {
            format!("Subnets for {title}")
        } else {
            format!("{title} を置くサブネットの組")
        };
        // 同じ VPC の同じ種類のサブネットを、ゾーンごとに 1 つ（先頭は置かれたサブネット）。1 つでも作れる
        let subnets = network::spread(cx, n);
        let props = map(vec![
            ("Description", s(&format!("Subnets for {id}"))),
            ("SubnetIds", list(subnets.iter().map(|i| r(i)).collect())),
        ]);
        out.add(Resource::new(
            &group_id,
            "AWS::ElastiCache::SubnetGroup",
            Group::Part,
            &n.id,
            &comment,
            props,
        ));

        let guard = list(vec![att(&network::security_group_id(cx, n), "GroupId")]);
        if is_memcached(n) {
            let props = map(vec![
                ("Engine", s(engine(n))),
                ("CacheNodeType", s(&class)),
                ("NumCacheNodes", Val::Num(1)),
                ("CacheSubnetGroupName", r(&group_id)),
                ("VpcSecurityGroupIds", guard),
                ("Port", Val::Num(port(n))),
                ("PreferredAvailabilityZone", zone(here.zone)),
                ("TransitEncryptionEnabled", Val::Bool(true)),
            ]);
            out.add(cx.part(n, "AWS::ElastiCache::CacheCluster", props));
        } else {
            let props = map(vec![
                ("ReplicationGroupDescription", s(&format!("Cache for {id}"))),
                ("Engine", s(engine(n))),
                ("CacheNodeType", s(&class)),
                ("NumCacheClusters", Val::Num(1)),
                ("CacheSubnetGroupName", r(&group_id)),
                ("SecurityGroupIds", guard),
                ("Port", Val::Num(port(n))),
                ("PreferredCacheClusterAZs", list(vec![zone(here.zone)])),
                ("TransitEncryptionEnabled", Val::Bool(true)),
                ("AtRestEncryptionEnabled", Val::Bool(true)),
            ]);
            out.add(cx.part(n, "AWS::ElastiCache::ReplicationGroup", props));
        }
        network::security_group(cx, n, out);

        if let Some(from) = replaced {
            out.notice(
                "adjusted",
                if cx.en {
                    format!(
                        "Changed the size of \"{title}\" from {from} to {class}. The size must look like \"{CLASS}\"."
                    )
                } else {
                    format!(
                        "「{title}」のサイズを {from} から {class} に変えました。サイズは「{CLASS}」のような形で書くためです。"
                    )
                },
                vec![n.id.clone()],
            );
        }
        let text = match (cx.en, is_memcached(n)) {
            (true, false) => format!(
                "Added what \"{title}\" needs but the diagram does not show: a subnet group. It has one node. Data is encrypted in transit and at rest, so connect with TLS. The engine version is not set, so the default version at creation is used."
            ),
            (true, true) => format!(
                "Added what \"{title}\" needs but the diagram does not show: a subnet group. It has one node. Data is encrypted in transit, so connect with TLS. Memcached cannot encrypt data at rest. The engine version is not set, so the default version at creation is used."
            ),
            (false, false) => format!(
                "「{title}」に、動かすのに要るが図にないものを足しました：サブネットグループ。ノードは 1 つです。転送中と保存時の暗号化を有効にしたので、接続には TLS を使ってください。エンジンのバージョンは指定していないので、作るときの既定のバージョンになります。"
            ),
            (false, true) => format!(
                "「{title}」に、動かすのに要るが図にないものを足しました：サブネットグループ。ノードは 1 つです。転送中の暗号化を有効にしたので、接続には TLS を使ってください。Memcached は、保存時の暗号化ができません。エンジンのバージョンは指定していないので、作るときの既定のバージョンになります。"
            ),
        };
        out.notice("adjusted", text, vec![n.id.clone()]);
    }

    /// 処理の部品 → キャッシュ：ネットワークの穴と、接続先の環境変数。IAM の権限は要らない（接続はネットワークだけで決まる）。
    fn incoming(&self, cx: &Ctx, w: &Wire, out: &mut Out) {
        if let Err(why) = network::open(cx, w, out, port(w.dst)) {
            return network::notice_blocked(cx, w, out, why);
        }
        let (host, port) = endpoint(w.dst, &w.z);
        w.env(out, "CACHE_HOST", host);
        w.env(out, "CACHE_PORT", port);
    }
}
