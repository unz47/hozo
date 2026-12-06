//! S3（バケット）。
//!
//! 自分に伝えること：`notify.lambda`・`notify.sqs`・`notify.sns`（通知先。値は相手の ARN、`depends_on` は先に要る許可）、
//! `notify.eventbridge`（EventBridge へイベントを送る。値は使わない）。
//!
//! バケットポリシーは 1 つのバケットに 1 つしか持てない。AWS のサービス（CloudFront、SES）に読み書きを許す線は、
//! `w.allow(out, バケット, …)` でステートメントを足す。ここで 1 つ（`{バケット}Policy`）にまとめて出す。

use super::{Part, eventbridge, sns};
use crate::ir::{Group, Val, att, list, map, owned, r, s, sub};
use crate::model::Node;
use crate::wire::{Ctx, Out, Wire, statement};

pub struct Def;

/// バケットの通知を受けられる相手か（関数・キュー・トピック）。FIFO のキューとトピックへは送れない。
fn notifiable(n: &Node) -> bool {
    match n.kind.as_str() {
        "lambda" => true,
        "sqs" => !n.flag("fifo", false),
        "sns" => !sns::is_fifo(n),
        _ => false,
    }
}

/// 通知先（最初につないだ 1 つ）。イベントの種類も条件も図では選べないので、どの線も同じ
/// 「オブジェクトの作成」になる。同じイベントの通知先を 2 つ書くと、S3 が設定を受けつけない。
fn destination<'a>(cx: &Ctx<'a>, bucket: &Node) -> Option<&'a Node> {
    let targets = cx.lines_from(bucket).into_iter();
    let mut targets = targets.filter_map(|e| cx.node(&e.target));
    targets.find(|t| notifiable(t) && cx.emits(t))
}

/// コードに出さない線の、お知らせ。
fn skip(cx: &Ctx, w: &Wire, out: &mut Out, ja: &str, en: &str) {
    let (from, to) = (cx.title(&w.src.id), cx.title(&w.dst.id));
    out.notice(
        "pending",
        if cx.en {
            format!("The line from \"{from}\" to \"{to}\" is not in the code. {en}")
        } else {
            format!("「{from}」から「{to}」への線は、コードに出していません。{ja}")
        },
        vec![w.edge.id.clone()],
    );
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Bucket")
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let block = Val::Bool(n.flag("block", true));
        let mut p = vec![
            (
                "PublicAccessBlockConfiguration",
                map(vec![
                    ("BlockPublicAcls", block.clone()),
                    ("BlockPublicPolicy", block.clone()),
                    ("IgnorePublicAcls", block.clone()),
                    ("RestrictPublicBuckets", block),
                ]),
            ),
            (
                "BucketEncryption",
                map(vec![(
                    "ServerSideEncryptionConfiguration",
                    list(vec![map(vec![(
                        "ServerSideEncryptionByDefault",
                        map(vec![("SSEAlgorithm", s("AES256"))]),
                    )])]),
                )]),
            ),
        ];
        if n.flag("versioning", false) {
            p.push((
                "VersioningConfiguration",
                map(vec![("Status", s("Enabled"))]),
            ));
        }
        // 通知先：（伝えられたことのキー、設定の名前、相手を入れる欄）
        let kinds = [
            ("notify.lambda", "LambdaConfigurations", "Function"),
            ("notify.sqs", "QueueConfigurations", "Queue"),
            ("notify.sns", "TopicConfigurations", "Topic"),
        ];
        let mut depends_on = Vec::new();
        let mut notify = Vec::new();
        for (key, name, field) in kinds {
            let targets = cx.facts(n, key);
            if targets.is_empty() {
                continue;
            }
            let items = targets
                .iter()
                .map(|f| {
                    depends_on.extend(f.depends_on.iter().cloned());
                    owned(
                        &f.edge,
                        map(vec![
                            ("Event", s("s3:ObjectCreated:*")),
                            (field, f.value.clone()),
                        ]),
                    )
                })
                .collect();
            notify.push((name, list(items)));
        }
        let buses = cx.facts(n, "notify.eventbridge");
        if !buses.is_empty() {
            let mut on = map(vec![("EventBridgeEnabled", Val::Bool(true))]);
            for f in buses {
                on = owned(&f.edge, on);
            }
            notify.push(("EventBridgeConfiguration", on));
        }
        if !notify.is_empty() {
            p.push(("NotificationConfiguration", map(notify)));
        }
        // 消してもデータを残す（2026-12-05 の判断。docs/decisions.md）
        out.add(
            cx.part(n, "AWS::S3::Bucket", map(p))
                .after(depends_on)
                .keep(Some("Retain"), Some("Retain")),
        );

        let title = cx.title(&n.id);
        let comment = if cx.en {
            format!("Who may use {title}")
        } else {
            format!("{title} を使える相手")
        };
        if let Some(res) = cx.resource_policy(n, "AWS::S3::BucketPolicy", "Bucket", &comment) {
            out.add(res);
        }
    }

    /// 処理の部品 → バケット：読み書きの権限と、バケットの名前。
    fn incoming(&self, _cx: &Ctx, w: &Wire, out: &mut Out) {
        let z = &w.z;
        let objects = sub(&format!("${{{z}.Arn}}/*"));
        let mut statements = Vec::new();
        if w.read {
            statements.push(statement(&["s3:GetObject"], objects.clone()));
            statements.push(statement(&["s3:ListBucket"], att(z, "Arn")));
        }
        if w.write {
            statements.push(statement(&["s3:PutObject", "s3:DeleteObject"], objects));
        }
        w.policy(out, w.src, w.verbs(), statements);
        w.env(out, "BUCKET_NAME", r(z));
    }

    fn outgoing(&self, cx: &Ctx, w: &Wire, out: &mut Out) {
        let z = &w.z;
        if matches!(w.dst.kind.as_str(), "lambda" | "sqs" | "sns") {
            if !notifiable(w.dst) {
                let (ja, en) = if w.dst.kind == "sns" {
                    (
                        "バケットの通知は、FIFO のトピックへは送れないためです。トピックの FIFO を外すと出ます。",
                        "A bucket cannot notify a FIFO topic. Turn FIFO off on the topic.",
                    )
                } else {
                    (
                        "バケットの通知は、FIFO のキューへは送れないためです。キューの FIFO を外すと出ます。",
                        "A bucket cannot notify a FIFO queue. Turn FIFO off on the queue.",
                    )
                };
                skip(cx, w, out, ja, en);
                return;
            }
            if let Some(used) = destination(cx, w.src).filter(|n| n.id != w.dst.id) {
                let used = cx.title(&used.id);
                skip(
                    cx,
                    w,
                    out,
                    &format!(
                        "バケットが同じイベント（オブジェクトの作成）を通知できる相手は、1 つだけのためです。「{used}」に通知しています。複数に配るには、あいだに SNS か EventBridge をはさみます。"
                    ),
                    &format!(
                        "A bucket can notify only one destination of the same event (object created), and \"{used}\" is used. To reach several, put SNS or EventBridge in between."
                    ),
                );
                return;
            }
        }
        match w.dst.kind.as_str() {
            "lambda" => {
                // バケットの ARN で絞るとバケットと待ちあいになるので、アカウントで絞る
                let props = map(vec![
                    ("Action", s("lambda:InvokeFunction")),
                    ("FunctionName", att(z, "Arn")),
                    ("Principal", s("s3.amazonaws.com")),
                    ("SourceAccount", r("AWS::AccountId")),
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
                w.tell(out, w.src, "notify.lambda", att(z, "Arn"), vec![id]);
            }
            "sqs" => {
                let st = map(vec![
                    ("Effect", s("Allow")),
                    ("Principal", map(vec![("Service", s("s3.amazonaws.com"))])),
                    ("Action", s("sqs:SendMessage")),
                    ("Resource", att(z, "Arn")),
                    (
                        "Condition",
                        map(vec![(
                            "StringEquals",
                            map(vec![("aws:SourceAccount", r("AWS::AccountId"))]),
                        )]),
                    ),
                ]);
                // 許可はキューの側で 1 つにまとめて出す。通知の設定は、その許可を待つ
                let id = w.allow(out, w.dst, w.src, vec!["send"], &["sqs:SendMessage"], st);
                w.tell(out, w.src, "notify.sqs", att(z, "Arn"), vec![id]);
            }
            "sns" => {
                // 許可はトピックの側で 1 つにまとめて出す。通知の設定は、その許可を待つ
                let id = sns::allow_publish(cx, w, out, w.dst, w.src, "s3.amazonaws.com");
                w.tell(out, w.src, "notify.sns", r(z), vec![id]);
            }
            "eventbridge" => {
                // バケットのイベントは既定のバスにしか届かない。そこから相手のバスへ送り直すルールを置く
                let role = eventbridge::role(w, &["events:PutEvents"], att(z, "Arn"));
                let role_id = role.id.clone();
                out.add(role);
                w.permit(out, w.src, vec!["send"], &["events:PutEvents"], &role_id);
                let props = map(vec![
                    (
                        "EventPattern",
                        map(vec![
                            ("source", list(vec![s("aws.s3")])),
                            (
                                "detail",
                                map(vec![("bucket", map(vec![("name", list(vec![r(&w.a)]))]))]),
                            ),
                        ]),
                    ),
                    (
                        "Targets",
                        list(vec![map(vec![
                            ("Id", s(z)),
                            ("Arn", att(z, "Arn")),
                            ("RoleArn", att(&role_id, "Arn")),
                        ])]),
                    ),
                ]);
                out.add(w.resource("Rule", "AWS::Events::Rule", Group::Wiring, props));
                w.tell(out, w.src, "notify.eventbridge", Val::Bool(true), vec![]);
                let (from, to) = (cx.title(&w.src.id), cx.title(&w.dst.id));
                out.notice(
                    "adjusted",
                    if cx.en {
                        format!(
                            "Added a rule that forwards the events of \"{from}\" to \"{to}\". Bucket events only reach the default bus."
                        )
                    } else {
                        format!(
                            "「{from}」のイベントを「{to}」へ送り直すルールを足しました。バケットのイベントは、既定のバスにしか届かないためです。"
                        )
                    },
                    vec![w.edge.id.clone()],
                );
            }
            _ => {}
        }
    }
}
