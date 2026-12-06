//! SNS（トピック）。
//!
//! トピックのポリシーは 1 つのトピックに 1 つしか持てない（あとから付けたものが前のものを上書きする）。
//! そのため、線ごとには出さず、ここで 1 つ（`{トピック}Policy`）にまとめて出す。
//! ほかの部品のファイルからは、`allow_publish` を呼べば足される。

use super::{Part, firehose};
use crate::ir::{Group, Val, att, list, map, r, s};
use crate::model::Node;
use crate::wire::{Ctx, Out, Wire, document, statement};

pub struct Def;

/// FIFO のトピックか。FIFO は、つなげる相手が限られる。
pub fn is_fifo(n: &Node) -> bool {
    n.flag("fifo", false)
}

/// トピック `topic`（線のどちらかの端）へ、AWS のサービス `service` が発行できるようにする。
/// `who` は、発行する側の部品。返すのはトピックのポリシーの論理 ID（`DependsOn` に使う）。
pub fn allow_publish(
    cx: &Ctx,
    w: &Wire,
    out: &mut Out,
    topic: &Node,
    who: &Node,
    service: &str,
) -> String {
    // 相手の ARN で絞ると、相手（バケットなど）と待ちあいになるので、アカウントで絞る
    let st = map(vec![
        ("Effect", s("Allow")),
        ("Principal", map(vec![("Service", s(service))])),
        ("Action", s("sns:Publish")),
        ("Resource", r(cx.lid(&topic.id))),
        (
            "Condition",
            map(vec![(
                "StringEquals",
                map(vec![("aws:SourceAccount", r("AWS::AccountId"))]),
            )]),
        ),
    ]);
    w.allow(out, topic, who, vec!["send"], &["sns:Publish"], st)
}

/// FIFO のせいで出せない線の、お知らせ。
fn skip_fifo(cx: &Ctx, w: &Wire, out: &mut Out, ja: &str, en: &str) {
    let (a, z) = (cx.title(&w.src.id), cx.title(&w.dst.id));
    out.notice(
        "pending",
        if cx.en {
            format!("The line from \"{a}\" to \"{z}\" is not in the code. {en}")
        } else {
            format!("「{a}」から「{z}」への線は、コードに出していません。{ja}")
        },
        vec![w.edge.id.clone()],
    );
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Topic")
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let mut p = Vec::new();
        if is_fifo(n) {
            p.push(("FifoTopic", Val::Bool(true)));
        }
        out.add(cx.part(n, "AWS::SNS::Topic", map(p)));

        let title = cx.title(&n.id);
        let comment = if cx.en {
            format!("Who may publish to {title}")
        } else {
            format!("{title} へ発行できる相手")
        };
        if let Some(res) = cx.resource_policy(n, "AWS::SNS::TopicPolicy", "Topics", &comment) {
            out.add(res);
        }
    }

    /// 処理の部品 → トピック：発行する権限と、トピックの ARN。
    fn incoming(&self, _cx: &Ctx, w: &Wire, out: &mut Out) {
        // トピックの `Ref` は ARN を返す
        let st = statement(&["sns:Publish"], r(&w.z));
        w.policy(out, w.src, vec!["send"], vec![st]);
        w.env(out, "TOPIC_ARN", r(&w.z));
    }

    fn outgoing(&self, cx: &Ctx, w: &Wire, out: &mut Out) {
        let (a, z) = (&w.a, &w.z);
        let fifo = is_fifo(w.src);
        // 購読（トピック → 相手）。`extra` は相手ごとの追加の設定
        let subscription = |protocol: &str, extra: Vec<(&str, Val)>, after: Vec<String>| {
            let mut p = vec![
                ("TopicArn", r(a)),
                ("Protocol", s(protocol)),
                ("Endpoint", att(z, "Arn")),
            ];
            p.extend(extra);
            w.resource(
                "Subscription",
                "AWS::SNS::Subscription",
                Group::Wiring,
                map(p),
            )
            .after(after)
        };
        match w.dst.kind.as_str() {
            "lambda" => {
                if fifo {
                    skip_fifo(
                        cx,
                        w,
                        out,
                        "FIFO のトピックは、関数へ直接は届けられないためです。あいだにキューをはさむと出ます。",
                        "A FIFO topic cannot deliver to a function directly. Put a queue between them.",
                    );
                    return;
                }
                let props = map(vec![
                    ("Action", s("lambda:InvokeFunction")),
                    ("FunctionName", att(z, "Arn")),
                    ("Principal", s("sns.amazonaws.com")),
                    ("SourceArn", r(a)),
                ]);
                let res = w.resource(
                    "Permission",
                    "AWS::Lambda::Permission",
                    Group::Permission,
                    props,
                );
                let id = res.id.clone();
                out.add(res);
                w.permit(out, w.src, vec!["invoke"], &["lambda:InvokeFunction"], &id);
                out.add(subscription("lambda", vec![], vec![id]));
            }
            "sqs" => {
                if !fifo && w.dst.flag("fifo", false) {
                    skip_fifo(
                        cx,
                        w,
                        out,
                        "FIFO のキューへ届けられるのは、FIFO のトピックだけのためです。トピックも FIFO にすると出ます。",
                        "Only a FIFO topic can deliver to a FIFO queue. Make the topic FIFO as well.",
                    );
                    return;
                }
                let st = map(vec![
                    ("Effect", s("Allow")),
                    ("Principal", map(vec![("Service", s("sns.amazonaws.com"))])),
                    ("Action", s("sqs:SendMessage")),
                    ("Resource", att(z, "Arn")),
                    (
                        "Condition",
                        map(vec![("ArnEquals", map(vec![("aws:SourceArn", r(a))]))]),
                    ),
                ]);
                // 許可はキューの側で 1 つにまとめて出す。購読は、その許可を待つ
                let id = w.allow(out, w.dst, w.src, vec!["send"], &["sqs:SendMessage"], st);
                out.add(subscription("sqs", vec![], vec![id]));
            }
            "firehose" => {
                if fifo {
                    skip_fifo(
                        cx,
                        w,
                        out,
                        "FIFO のトピックは、Firehose へは届けられないためです。",
                        "A FIFO topic cannot deliver to Firehose.",
                    );
                    return;
                }
                // 入力元が Kinesis の Firehose へは、直接送れない（お知らせは Firehose の側が出す）
                if !firehose::accepts_put(cx, w.dst) {
                    return;
                }
                // SNS が Firehose へ書きこむときに使うロール。アクションは SNS の手引きにある組
                let actions = [
                    "firehose:DescribeDeliveryStream",
                    "firehose:ListDeliveryStreams",
                    "firehose:ListTagsForDeliveryStream",
                    "firehose:PutRecord",
                    "firehose:PutRecordBatch",
                ];
                let props = map(vec![
                    (
                        "AssumeRolePolicyDocument",
                        document(vec![map(vec![
                            ("Effect", s("Allow")),
                            ("Principal", map(vec![("Service", s("sns.amazonaws.com"))])),
                            ("Action", s("sts:AssumeRole")),
                        ])]),
                    ),
                    (
                        "Policies",
                        list(vec![map(vec![
                            ("PolicyName", s(&w.id(""))),
                            (
                                "PolicyDocument",
                                document(vec![statement(&actions, att(z, "Arn"))]),
                            ),
                        ])]),
                    ),
                ]);
                let res = w.resource("Role", "AWS::IAM::Role", Group::Permission, props);
                let id = res.id.clone();
                out.add(res);
                w.permit(out, w.src, vec!["send"], &actions, &id);
                out.add(subscription(
                    "firehose",
                    vec![("SubscriptionRoleArn", att(&id, "Arn"))],
                    vec![],
                ));
            }
            _ => {}
        }
    }
}
