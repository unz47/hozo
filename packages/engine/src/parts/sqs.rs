//! SQS（キュー）。
//!
//! 自分に伝えること：`timeout`（このキューから受け取る関数のタイムアウト。値は秒）。
//!
//! キューのポリシーは 1 つのキューに 1 つしか持てない。AWS のサービス（S3、SNS）からの送信を許す線は、
//! `w.allow(out, キュー, …)` でステートメントを足す。ここで 1 つ（`{キュー}Policy`）にまとめて出す。

use super::Part;
use crate::ir::{Group, Val, att, map, r};
use crate::model::Node;
use crate::wire::{Ctx, Out, Wire, statement};

pub struct Def;

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Queue")
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let title = cx.title(&n.id);
        let mut visibility = n.number("visibility", 30, 0, 43200);
        // 受け取る関数のタイムアウトの最大
        let mut slowest: Option<(i64, &str)> = None;
        for f in cx.facts(n, "timeout") {
            if let Val::Num(timeout) = f.value
                && slowest.is_none_or(|(top, _)| timeout > top)
            {
                slowest = Some((timeout, &f.other_node));
            }
        }
        if let Some((timeout, func)) = slowest
            && timeout > visibility
        {
            out.notice(
                "adjusted",
                if cx.en {
                    format!(
                        "Raised the visibility timeout of \"{title}\" from {visibility} to {timeout} seconds. Creation fails when it is shorter than the timeout of \"{}\", which receives from it.",
                        cx.title(func)
                    )
                } else {
                    format!(
                        "「{title}」の可視性を {visibility} 秒から {timeout} 秒に合わせました。受け取る「{}」のタイムアウトより短いと、作成に失敗するためです。",
                        cx.title(func)
                    )
                },
                vec![n.id.clone(), func.to_string()],
            );
            visibility = timeout;
        }
        let mut p = vec![("VisibilityTimeout", Val::Num(visibility))];
        if n.flag("fifo", false) {
            p.push(("FifoQueue", Val::Bool(true)));
        }
        out.add(cx.part(n, "AWS::SQS::Queue", map(p)));

        let comment = if cx.en {
            format!("Who may send to {title}")
        } else {
            format!("{title} へ送れる相手")
        };
        if let Some(res) = cx.resource_policy(n, "AWS::SQS::QueuePolicy", "Queues", &comment) {
            out.add(res);
        }
    }

    /// 処理の部品 → キュー：送る権限と、キューの URL。
    fn incoming(&self, _cx: &Ctx, w: &Wire, out: &mut Out) {
        let st = statement(&["sqs:SendMessage"], att(&w.z, "Arn"));
        w.policy(out, w.src, vec!["send"], vec![st]);
        w.env(out, "QUEUE_URL", r(&w.z));
    }

    fn outgoing(&self, _cx: &Ctx, w: &Wire, out: &mut Out) {
        if w.dst.kind != "lambda" {
            return;
        }
        // キュー → 関数：受け取る権限と、イベントの受け渡し
        let (a, z) = (&w.a, &w.z);
        let st = statement(
            &[
                "sqs:ReceiveMessage",
                "sqs:DeleteMessage",
                "sqs:GetQueueAttributes",
            ],
            att(a, "Arn"),
        );
        let policy_id = w.policy(out, w.dst, vec!["receive"], vec![st]);
        let props = map(vec![
            ("EventSourceArn", att(a, "Arn")),
            ("FunctionName", r(z)),
        ]);
        // 権限が付く前に作ると失敗するので、ポリシーを待つ
        out.add(
            w.resource(
                "Mapping",
                "AWS::Lambda::EventSourceMapping",
                Group::Wiring,
                props,
            )
            .after(vec![policy_id]),
        );
        let timeout = w.dst.number("timeout", 3, 1, 900);
        w.tell(out, w.src, "timeout", Val::Num(timeout), vec![]);
    }
}
