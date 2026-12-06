//! OpenSearch（検索）。VPC の中のドメインとして出す。サブネットの箱に置かれるまでは、コードに出ない。
//!
//! - ドメイン（`{id}`）と、セキュリティグループ（`{id}SecurityGroup`。HTTPS の 443 を、線が 1 本ずつあける）
//! - 保存時とノード間の暗号化、HTTPS の強制は、いつも入れる
//! - ドメインのアクセスポリシーは付けない。付けなければ、署名のない要求は通らず、
//!   通るのは IAM で許されたロールだけになる（線が、相手のロールにポリシーを足す）
//! - エンジンのバージョンは書かない（書かなければ、作ったときの最新の OpenSearch になる）
//!
//! 自分に伝えることは、いまはない。ほかの部品は、ARN を `!GetAtt {id}.Arn`、
//! 入口（ホスト名）を `!GetAtt {id}.DomainEndpoint` で参照する。

use super::Part;
use crate::ir::{Val, att, list, map, r, s, sub};
use crate::model::Node;
use crate::network;
use crate::wire::{Ctx, Out, Wire, statement};

pub struct Def;

/// ドメインが受けつけるポート（HTTPS）。
pub const PORT: i64 = 443;

const CLASS: &str = "t3.small.search";

/// データノードの台数。
fn count(n: &Node) -> i64 {
    n.number("count", 1, 1, i64::MAX)
}

/// 2 つのゾーンに分けて置くか。偶数の台数で、同じ種類のサブネットが 2 つのゾーンにあるときだけ分ける。
fn zoned(cx: &Ctx, n: &Node) -> bool {
    let c = count(n);
    c >= 2 && c % 2 == 0 && network::spread(cx, n).len() >= network::ZONES
}

/// ドメインをつなぐサブネットの論理 ID。先頭は、置かれたサブネット。
/// 1 つのゾーンに置くときは 1 つ、2 つのゾーンに分けるときは 2 つ（ゾーンの数と同じでないと、作成に失敗する）。
pub fn subnets(cx: &Ctx, n: &Node) -> Vec<String> {
    let mut all = network::spread(cx, n);
    all.truncate(if zoned(cx, n) { network::ZONES } else { 1 });
    all
}

/// EBS のボリュームを付けられるサイズか。本体にディスクを持つ系統（i3、r6gd など）には付けられない。
fn takes_ebs(class: &str) -> bool {
    let family = class.split('.').next().unwrap_or("");
    !(family.starts_with('i') || family.starts_with("oi") || family.ends_with('d'))
}

/// 論理 ID から、部品の呼び名を引く。
fn title_of<'a>(cx: &'a Ctx, lid: &str) -> &'a str {
    let found = cx.nodes().iter().find(|n| cx.lid_of(&n.id) == Some(lid));
    found.map_or("", |n| cx.title(&n.id))
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("SearchDomain")
    }

    fn emits(&self, cx: &Ctx, n: &Node) -> bool {
        network::place(cx, n).is_some()
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        if network::place(cx, n).is_none() {
            return network::notice_unplaced(cx, n, out);
        }
        let Some(group) = network::security_group(cx, n, out) else {
            return;
        };
        let title = cx.title(&n.id);
        let class = n.text("class").map(str::trim).filter(|c| !c.is_empty());
        let class = class.unwrap_or(CLASS);
        let (count, zoned) = (count(n), zoned(cx, n));
        let subnets = subnets(cx, n);

        let mut cluster = vec![
            ("InstanceType", s(class)),
            ("InstanceCount", Val::Num(count)),
        ];
        if zoned {
            cluster.push(("ZoneAwarenessEnabled", Val::Bool(true)));
            cluster.push((
                "ZoneAwarenessConfig",
                map(vec![(
                    "AvailabilityZoneCount",
                    Val::Num(network::ZONES as i64),
                )]),
            ));
        }
        let mut p = vec![("ClusterConfig", map(cluster))];
        if takes_ebs(class) {
            // t3 などは、EBS のボリュームがないと作れない。大きさは、どのサイズでも通る最小にしている
            p.push((
                "EBSOptions",
                map(vec![
                    ("EBSEnabled", Val::Bool(true)),
                    ("VolumeType", s("gp3")),
                    ("VolumeSize", Val::Num(10)),
                ]),
            ));
        }
        p.push((
            "VPCOptions",
            map(vec![
                ("SubnetIds", list(subnets.iter().map(|id| r(id)).collect())),
                ("SecurityGroupIds", list(vec![group])),
            ]),
        ));
        // 保存時とノード間の暗号化、HTTPS の強制
        let on = || map(vec![("Enabled", Val::Bool(true))]);
        p.push(("EncryptionAtRestOptions", on()));
        p.push(("NodeToNodeEncryptionOptions", on()));
        p.push((
            "DomainEndpointOptions",
            map(vec![
                ("EnforceHTTPS", Val::Bool(true)),
                ("TLSSecurityPolicy", s("Policy-Min-TLS-1-2-PFS-2023-10")),
            ]),
        ));
        // 消してもデータを残す（2026-12-05 の判断。docs/decisions.md）
        out.add(
            cx.part(n, "AWS::OpenSearchService::Domain", map(p))
                .keep(Some("Retain"), Some("Retain")),
        );

        if zoned {
            let other = title_of(cx, &subnets[1]);
            out.notice(
                "adjusted",
                if cx.en {
                    format!(
                        "Spread the {count} nodes of \"{title}\" over two Availability Zones, using the subnet \"{other}\" as well. This keeps the domain running if one zone fails."
                    )
                } else {
                    format!(
                        "「{title}」の {count} 台を、サブネット「{other}」も使って、2 つのアベイラビリティゾーンに分けて置きました。片方のゾーンが止まっても動きつづけるようにするためです。"
                    )
                },
                vec![n.id.clone()],
            );
        } else if count >= 3 && network::spread(cx, n).len() >= network::ZONES {
            out.notice(
                "adjusted",
                if cx.en {
                    format!(
                        "Placed all {count} nodes of \"{title}\" in one Availability Zone, because an odd number cannot be split evenly between two zones. Make the count even and they are spread over two zones."
                    )
                } else {
                    format!(
                        "「{title}」の {count} 台は、1 つのアベイラビリティゾーンにまとめて置きました。奇数の台数は、2 つのゾーンに同じ数ずつ分けられないためです。台数を偶数にすると、2 つのゾーンに分かれます。"
                    )
                },
                vec![n.id.clone()],
            );
        }
        // VPC の中のドメインは、アカウントにサービスリンクロールがないと作れない。
        // スタックで作ると、すでにあるアカウントでは作成に失敗するので、出さずに知らせる。
        // アカウントに 1 つあればよいので、お知らせは最初のドメインが 1 件だけ出す
        let all = cx.nodes().iter();
        let domains: Vec<&Node> = all.filter(|d| d.kind == n.kind && cx.emits(d)).collect();
        if domains.first().is_some_and(|d| d.id == n.id) {
            out.notice(
                "adjusted",
                if cx.en {
                    "The service-linked role that OpenSearch needs to run inside a VPC (AWSServiceRoleForAmazonOpenSearchService) is not in the code, because creating it fails in an account that already has it. If this account has never had an OpenSearch domain in a VPC, create the role first: aws iam create-service-linked-role --aws-service-name opensearchservice.amazonaws.com".to_string()
                } else {
                    "OpenSearch を VPC の中で動かすのに要るサービスリンクロール（AWSServiceRoleForAmazonOpenSearchService）は、コードに出していません。すでにあるアカウントでは、作成に失敗するためです。VPC の中に OpenSearch を作るのが初めてのアカウントでは、先に作ってください：aws iam create-service-linked-role --aws-service-name opensearchservice.amazonaws.com".to_string()
                },
                domains.iter().map(|d| d.id.clone()).collect(),
            );
        }
    }

    /// 処理の部品 → ドメイン：443 の穴、読み書きの権限、ドメインの入口。
    fn incoming(&self, cx: &Ctx, w: &Wire, out: &mut Out) {
        if let Err(why) = network::open(cx, w, out, PORT) {
            return network::notice_blocked(cx, w, out, why);
        }
        let z = &w.z;
        let all = sub(&format!("${{{z}.Arn}}/*"));
        let mut statements = Vec::new();
        if w.write {
            let mut actions = vec![
                "es:ESHttpPost",
                "es:ESHttpPut",
                "es:ESHttpPatch",
                "es:ESHttpDelete",
            ];
            if w.read {
                actions.extend(["es:ESHttpGet", "es:ESHttpHead"]);
            }
            statements.push(statement(&actions, all));
        } else {
            statements.push(statement(&["es:ESHttpGet", "es:ESHttpHead"], all));
            // 検索は、本文を POST で送るクライアントが多い。POST は書きこみにも使うので、読むための入口だけに絞る
            let paths = ["_search", "_search/scroll", "_msearch", "_mget", "_count"];
            let mut targets = Vec::new();
            for path in paths {
                targets.push(sub(&format!("${{{z}.Arn}}/{path}")));
                targets.push(sub(&format!("${{{z}.Arn}}/*/{path}")));
            }
            statements.push(statement(&["es:ESHttpPost"], list(targets)));
        }
        w.policy(out, w.src, w.verbs(), statements);
        w.env(out, "OPENSEARCH_ENDPOINT", att(z, "DomainEndpoint"));
    }
}
