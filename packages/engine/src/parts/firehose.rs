//! Firehose（配送）。配信ストリームと、そのロールを出す。
//!
//! 配信先（S3）がないと作れないので、つながるまではコードに出さない。
//! OpenSearch へ配信するときも、S3 が要る（届けられなかったレコードの置き場。Firehose の決まり）。
//! S3 と OpenSearch の両方につないだときは、OpenSearch を配信先にして、同じレコードを S3 にも残す
//! （S3 への線だけのときと同じく、すべてのレコードが S3 に入る）。
//! OpenSearch は VPC の中にあるので、Firehose は、ドメインのサブネットにネットワークの口（ENI）を作って届ける。
//! 出ないあいだは、ほかの部品からの線は届かない（`emits`。`build` が飛ばす）。
//! ほかの部品から Firehose へ直接送る線（`firehose:PutRecord`）を書くときは、`accepts_put` を確かめること。
//! 入力元が Kinesis のあいだは、ほかからは送れない。
//!
//! 自分に伝えること：
//! - `dest.s3`（配信先のバケット。値はバケットの ARN、`depends_on` は先に要るポリシー）
//! - `dest.opensearch`（配信先のドメイン。値は `DomainARN`・`IndexName`・`VpcConfiguration` の組、
//!   `depends_on` は先に要るポリシーと、セキュリティグループの穴）
//! - `source.kinesis`（入力元のストリーム。値はストリームの ARN、`depends_on` は先に要るポリシー）

use std::collections::HashSet;

use super::Part;
use super::kinesis::{first_source, first_target};
use super::opensearch;
use crate::ir::{Group, Resource, Val, att, list, map, owned, r, s, sub};
use crate::model::Node;
use crate::network;
use crate::wire::{Ctx, Out, Wire, document, statement};

pub struct Def;

/// 配信先（最初につないだ S3）。配信先は 1 つしか持てない。
pub fn destination<'a>(cx: &Ctx<'a>, n: &Node) -> Option<&'a Node> {
    first_target(cx, n, "s3")
}

/// 配信先の OpenSearch（最初につないだ、コードに出るもの）。配信先は 1 つしか持てない。
pub fn search<'a>(cx: &Ctx<'a>, n: &Node) -> Option<&'a Node> {
    let lines = cx.edges().iter().filter(|e| e.source == n.id);
    let mut targets = lines.filter_map(|e| cx.node(&e.target));
    targets.find(|t| t.kind == "opensearch" && cx.emits(t))
}

/// 入力元の Kinesis（最初につないだもの）。なければ、直接受け取る。
pub fn source<'a>(cx: &Ctx<'a>, n: &Node) -> Option<&'a Node> {
    first_source(cx, n, "kinesis")
}

/// この Firehose がコードに出るか（配信先があるか）。
pub fn ready(cx: &Ctx, n: &Node) -> bool {
    destination(cx, n).is_some()
}

/// この Firehose に直接送れるか（`firehose:PutRecord`）。
/// 入力元が Kinesis のときは、ほかからは直接送れない（AWS 側の制約）。
pub fn accepts_put(cx: &Ctx, n: &Node) -> bool {
    ready(cx, n) && source(cx, n).is_none()
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("DeliveryStream")
    }

    fn emits(&self, cx: &Ctx, n: &Node) -> bool {
        ready(cx, n)
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let title = cx.title(&n.id);
        let Some(dest) = cx.facts(n, "dest.s3").into_iter().next() else {
            let text = match (search(cx, n).map(|d| cx.title(&d.id)), cx.en) {
                (Some(domain), true) => format!(
                    "\"{title}\" is not in the code yet. To deliver to \"{domain}\", Firehose also needs an S3 bucket to keep the records it could not deliver. Connect it to S3 as well and it will appear."
                ),
                (Some(domain), false) => format!(
                    "「{title}」は、まだコードに出ません。「{domain}」へ配信するときも、届けられなかったレコードの置き場として S3 が要るためです。S3 にもつなぐと出ます。"
                ),
                (None, true) => format!(
                    "\"{title}\" is not in the code yet. It cannot be created without a destination. Connect it to S3 and it will appear."
                ),
                (None, false) => format!(
                    "「{title}」は、まだコードに出ません。配信先がないと作れないためです。S3 につなぐと出ます。"
                ),
            };
            out.notice(
                "pending",
                text,
                // つないである線も、出るまではコードにならない
                [vec![n.id.clone()], cx.line_ids(n)].concat(),
            );
            return;
        };
        skipped(cx, n, out);

        let role = cx.role_of(n);
        let mut depends_on = dest.depends_on.clone();
        let mut p = Vec::new();
        if let Some(f) = cx.facts(n, "source.kinesis").into_iter().next() {
            depends_on.extend(f.depends_on.iter().cloned());
            p.push(("DeliveryStreamType", s("KinesisStreamAsSource")));
            p.push((
                "KinesisStreamSourceConfiguration",
                owned(
                    &f.edge,
                    map(vec![
                        ("KinesisStreamARN", f.value.clone()),
                        ("RoleARN", att(&role, "Arn")),
                    ]),
                ),
            ));
        } else {
            p.push(("DeliveryStreamType", s("DirectPut")));
            // 保存時の暗号化。入力元が Kinesis のときは指定できない（ストリームの側の暗号化に従う）
            p.push((
                "DeliveryStreamEncryptionConfigurationInput",
                map(vec![("KeyType", s("AWS_OWNED_CMK"))]),
            ));
        }
        let bucket = owned(
            &dest.edge,
            map(vec![
                ("BucketARN", dest.value.clone()),
                ("RoleARN", att(&role, "Arn")),
                (
                    "BufferingHints",
                    map(vec![(
                        "IntervalInSeconds",
                        Val::Num(n.number("buffer", 300, 0, 900)),
                    )]),
                ),
            ]),
        );
        match cx.facts(n, "dest.opensearch").into_iter().next() {
            Some(f) => {
                depends_on.extend(f.depends_on.iter().cloned());
                let mut config = match &f.value {
                    Val::Map(entries) => entries.clone(),
                    _ => Vec::new(),
                };
                let more = [
                    ("RoleARN", att(&role, "Arn")),
                    (
                        "BufferingHints",
                        map(vec![(
                            "IntervalInSeconds",
                            Val::Num(n.number("buffer", 300, 0, 900)),
                        )]),
                    ),
                    // S3 への線も引いてあるので、すべてのレコードを S3 にも残す
                    ("S3BackupMode", s("AllDocuments")),
                    ("S3Configuration", bucket),
                ];
                config.extend(more.into_iter().map(|(k, v)| (k.to_string(), v)));
                p.push((
                    "AmazonopensearchserviceDestinationConfiguration",
                    owned(&f.edge, Val::Map(config)),
                ));
            }
            None => p.push(("ExtendedS3DestinationConfiguration", bucket)),
        }
        // 権限が付く前に作ると、配信先を確かめるところで失敗するので、ポリシーを待つ
        out.add(
            cx.part(n, "AWS::KinesisFirehose::DeliveryStream", map(p))
                .after(depends_on),
        );

        let comment = if cx.en {
            format!("Delivery role for {title}")
        } else {
            format!("{title} の配信ロール")
        };
        // ほかのアカウントの Firehose に使われないように、アカウントで絞る
        let props = map(vec![(
            "AssumeRolePolicyDocument",
            document(vec![map(vec![
                ("Effect", s("Allow")),
                (
                    "Principal",
                    map(vec![("Service", s("firehose.amazonaws.com"))]),
                ),
                ("Action", s("sts:AssumeRole")),
                (
                    "Condition",
                    map(vec![(
                        "StringEquals",
                        map(vec![("aws:SourceAccount", r("AWS::AccountId"))]),
                    )]),
                ),
            ])]),
        )]);
        out.add(Resource::new(
            &role,
            "AWS::IAM::Role",
            Group::Permission,
            &n.id,
            &comment,
            props,
        ));
    }

    /// 処理の部品 → Firehose：送る権限と、配信ストリームの名前。
    fn incoming(&self, cx: &Ctx, w: &Wire, out: &mut Out) {
        // コードに出ないとき、直接送れないときは出さない（お知らせは `emit` が出す）
        if !accepts_put(cx, w.dst) {
            return;
        }
        let st = statement(
            &["firehose:PutRecord", "firehose:PutRecordBatch"],
            att(&w.z, "Arn"),
        );
        w.policy(out, w.src, vec!["send"], vec![st]);
        w.env(out, "DELIVERY_STREAM_NAME", r(&w.z));
    }

    fn outgoing(&self, cx: &Ctx, w: &Wire, out: &mut Out) {
        if w.dst.kind == "opensearch" {
            return to_search(cx, w, out);
        }
        // 配信先にするのは、最初につないだ S3 だけ（2 つめからのお知らせは `emit` が出す）
        if w.dst.kind != "s3" || destination(cx, w.src).is_none_or(|n| n.id != w.dst.id) {
            return;
        }
        // Firehose → バケット：Firehose のロールに、書きこむ権限を付ける
        let z = &w.z;
        let statements = vec![
            statement(
                &[
                    "s3:GetBucketLocation",
                    "s3:ListBucket",
                    "s3:ListBucketMultipartUploads",
                ],
                att(z, "Arn"),
            ),
            statement(
                &["s3:PutObject", "s3:GetObject", "s3:AbortMultipartUpload"],
                sub(&format!("${{{z}.Arn}}/*")),
            ),
        ];
        let policy_id = w.policy(out, w.src, vec!["write"], statements);
        w.tell(out, w.src, "dest.s3", att(z, "Arn"), vec![policy_id]);
    }
}

/// Firehose → OpenSearch：Firehose のロールに、ドメインへ書きこむ権限と、VPC にネットワークの口を作る権限を付ける。
/// ドメインは VPC の中にあるので、Firehose 用のセキュリティグループを作り、ドメインの 443 をそこからだけあける。
fn to_search(cx: &Ctx, w: &Wire, out: &mut Out) {
    // S3 がないときは Firehose が出ない。配信先にするのは、最初につないだドメインだけ
    // （どちらも、お知らせは `emit` が出す）
    let chosen = search(cx, w.src).is_some_and(|n| n.id == w.dst.id);
    if !ready(cx, w.src) || !chosen || network::place(cx, w.dst).is_none() {
        return;
    }
    let (a, z) = (&w.a, &w.z);
    // インデックスの名前は小文字。Firehose ごとに分ける
    let index = a.to_lowercase();
    let arn = |path: &str| sub(&format!("${{{z}.Arn}}/{path}"));
    let statements = vec![
        statement(
            &[
                "es:DescribeDomain",
                "es:DescribeDomains",
                "es:DescribeDomainConfig",
                "es:ESHttpPost",
                "es:ESHttpPut",
            ],
            list(vec![att(z, "Arn"), arn("*")]),
        ),
        // 配信の前に、Firehose がクラスターとインデックスの様子を確かめるための入口
        statement(
            &["es:ESHttpGet"],
            list(vec![
                arn("_all/_settings"),
                arn("_cluster/stats"),
                arn(&format!("{index}*/_mapping")),
                arn(&format!("{index}*/_mapping/*")),
                arn("_nodes"),
                arn("_nodes/stats"),
                arn("_nodes/*/stats"),
                arn("_stats"),
                arn(&format!("{index}*/_stats")),
                arn(""),
            ]),
        ),
        // VPC の中へ届けるための、ネットワークの口（ENI）の操作。リソースを指定できないアクション
        statement(
            &[
                "ec2:DescribeVpcs",
                "ec2:DescribeVpcAttribute",
                "ec2:DescribeSubnets",
                "ec2:DescribeSecurityGroups",
                "ec2:DescribeNetworkInterfaces",
                "ec2:CreateNetworkInterface",
                "ec2:CreateNetworkInterfacePermission",
                "ec2:DeleteNetworkInterface",
            ],
            s("*"),
        ),
    ];
    let policy_id = w.policy(out, w.src, vec!["write"], statements);

    // Firehose は箱に入らない部品なので、線ごとのセキュリティグループを、ドメインの VPC に作る
    let Ok(door) = network::open_from_outside(cx, w, out, opensearch::PORT) else {
        return;
    };
    let (group_id, ingress_id) = (door.group_id, door.ingress_id);

    let subnets = opensearch::subnets(cx, w.dst);
    let value = map(vec![
        ("DomainARN", att(z, "Arn")),
        ("IndexName", s(&index)),
        (
            "VpcConfiguration",
            map(vec![
                ("RoleARN", att(&cx.role_of(w.src), "Arn")),
                ("SubnetIds", list(subnets.iter().map(|id| r(id)).collect())),
                ("SecurityGroupIds", list(vec![att(&group_id, "GroupId")])),
            ]),
        ),
    ]);
    w.tell(
        out,
        w.src,
        "dest.opensearch",
        value,
        vec![policy_id, ingress_id],
    );

    let (title, domain) = (cx.title(&w.src.id), cx.title(&w.dst.id));
    let bucket = destination(cx, w.src).map_or("", |n| cx.title(&n.id));
    out.notice(
        "adjusted",
        if cx.en {
            format!(
                "\"{title}\" delivers to the index \"{index}\" of \"{domain}\", and keeps every record in \"{bucket}\" as well, because it is connected to both. A security group ({group_id}) was added so that Firehose can reach \"{domain}\" inside the VPC."
            )
        } else {
            format!(
                "「{title}」は、「{domain}」のインデックス「{index}」へ配信し、同じレコードを「{bucket}」にも残します。両方につながっているためです。VPC の中の「{domain}」に届くように、Firehose 用のセキュリティグループ（{group_id}）を足しました。"
            )
        },
        vec![w.src.id.clone(), w.edge.id.clone()],
    );
}

/// コードに出なかった線を、お知らせに出す。
fn skipped(cx: &Ctx, n: &Node, out: &mut Out) {
    let title = cx.title(&n.id);
    let en = cx.en;
    let mut seen = HashSet::new();
    let dest = destination(cx, n);
    let src = source(cx, n);
    let domain = search(cx, n);
    for e in cx.edges() {
        if !seen.insert((e.source.as_str(), e.target.as_str())) {
            continue;
        }
        // 相手がコードにならない線（未対応の部品など）は、ここでは触れない
        let text = if e.source == n.id {
            let (Some(other), Some(dest)) = (cx.node(&e.target), dest) else {
                continue;
            };
            // 2 つめからのドメイン。コードに出ないドメインへの線は、ドメインの側のお知らせに入っている
            let spare = other.kind == "opensearch" && cx.emits(other);
            let used = match (spare, domain) {
                (true, Some(d)) if d.id != other.id => d,
                (true, _) => continue,
                _ if other.kind != "s3" || other.id == dest.id => continue,
                _ => dest,
            };
            let (other, used) = (cx.title(&other.id), cx.title(&used.id));
            if en {
                format!(
                    "The line from \"{title}\" to \"{other}\" is not in the code. Firehose delivers to only one destination, and \"{used}\" is used."
                )
            } else {
                format!(
                    "「{title}」から「{other}」への線は、コードに出ていません。配信先にできるのは 1 つだけのためです。「{used}」に配信しています。"
                )
            }
        } else if e.target == n.id {
            let (Some(other), Some(src)) = (cx.node(&e.source), src) else {
                continue;
            };
            if other.id == src.id || cx.lid_of(&other.id).is_none() {
                continue;
            }
            let (other, used) = (cx.title(&other.id), cx.title(&src.id));
            if en {
                format!(
                    "The line from \"{other}\" to \"{title}\" is not in the code. While Firehose reads from Kinesis (\"{used}\"), nothing else can send to it. Send to \"{used}\" instead and it will appear."
                )
            } else {
                format!(
                    "「{other}」から「{title}」への線は、コードに出ていません。入力元が Kinesis（「{used}」）のあいだは、ほかから送れないためです。「{used}」へ送る線にすると出ます。"
                )
            }
        } else {
            continue;
        };
        out.notice("pending", text, vec![e.id.clone()]);
    }
}
