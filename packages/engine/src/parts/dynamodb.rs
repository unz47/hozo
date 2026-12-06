//! DynamoDB（テーブル）。
//!
//! 自分に伝えること：`stream`（このテーブルの変更を受け取る線がある。ストリームを有効にする）、
//! `kinesis`（変更を流す先の Kinesis。値はストリームの ARN）。

use super::Part;
use super::kinesis::first_target;
use crate::ir::{Group, Val, att, list, map, owned, r, s, sub};
use crate::model::Node;
use crate::wire::{Ctx, Out, Wire, statement};

pub struct Def;

/// キーの名前（項目 `pk`）。空なら `id`。
pub fn key_of(n: &Node) -> &str {
    n.text("pk")
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .unwrap_or("id")
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Table")
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let key = key_of(n);
        let mut p = vec![
            (
                "AttributeDefinitions",
                list(vec![map(vec![
                    ("AttributeName", s(key)),
                    ("AttributeType", s("S")),
                ])]),
            ),
            (
                "KeySchema",
                list(vec![map(vec![
                    ("AttributeName", s(key)),
                    ("KeyType", s("HASH")),
                ])]),
            ),
        ];
        if n.text("billing") == Some("プロビジョンド") {
            p.push(("BillingMode", s("PROVISIONED")));
            p.push((
                "ProvisionedThroughput",
                map(vec![
                    ("ReadCapacityUnits", Val::Num(5)),
                    ("WriteCapacityUnits", Val::Num(5)),
                ]),
            ));
        } else {
            p.push(("BillingMode", s("PAY_PER_REQUEST")));
        }
        let streams = cx.facts(n, "stream");
        if !streams.is_empty() {
            let mut spec = map(vec![("StreamViewType", s("NEW_AND_OLD_IMAGES"))]);
            for f in streams {
                spec = owned(&f.edge, spec);
            }
            p.push(("StreamSpecification", spec));
        }
        if let Some(f) = cx.facts(n, "kinesis").first() {
            let spec = map(vec![("StreamArn", f.value.clone())]);
            p.push(("KinesisStreamSpecification", owned(&f.edge, spec)));
        }
        // 消してもデータを残す（2026-12-05 の判断。docs/decisions.md）
        out.add(
            cx.part(n, "AWS::DynamoDB::Table", map(p))
                .keep(Some("Retain"), Some("Retain")),
        );
    }

    /// 処理の部品 → テーブル：読み書きの権限と、テーブルの名前。
    fn incoming(&self, _cx: &Ctx, w: &Wire, out: &mut Out) {
        let z = &w.z;
        let mut actions = Vec::new();
        if w.read {
            actions.extend([
                "dynamodb:GetItem",
                "dynamodb:BatchGetItem",
                "dynamodb:Query",
                "dynamodb:Scan",
            ]);
        }
        if w.write {
            actions.extend([
                "dynamodb:PutItem",
                "dynamodb:UpdateItem",
                "dynamodb:DeleteItem",
                "dynamodb:BatchWriteItem",
            ]);
        }
        let target = list(vec![att(z, "Arn"), sub(&format!("${{{z}.Arn}}/index/*"))]);
        w.policy(out, w.src, w.verbs(), vec![statement(&actions, target)]);
        w.env(out, "TABLE_NAME", r(z));
    }

    fn outgoing(&self, cx: &Ctx, w: &Wire, out: &mut Out) {
        if w.dst.kind == "kinesis" {
            to_kinesis(cx, w, out);
        }
        if w.dst.kind != "lambda" {
            return;
        }
        // テーブル → 関数：ストリームを読む権限と、イベントの受け渡し
        let (a, z) = (&w.a, &w.z);
        let statements = vec![
            statement(
                &[
                    "dynamodb:GetRecords",
                    "dynamodb:GetShardIterator",
                    "dynamodb:DescribeStream",
                ],
                att(a, "StreamArn"),
            ),
            statement(&["dynamodb:ListStreams"], s("*")),
        ];
        let policy_id = w.policy(out, w.dst, vec!["stream"], statements);
        let props = map(vec![
            ("EventSourceArn", att(a, "StreamArn")),
            ("FunctionName", r(z)),
            ("StartingPosition", s("LATEST")),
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
        w.tell(out, w.src, "stream", Val::Bool(true), vec![]);
    }
}

/// テーブル → Kinesis：変更を、そのままストリームに流す。
fn to_kinesis(cx: &Ctx, w: &Wire, out: &mut Out) {
    // 流す先は、テーブル 1 つにつき 1 つだけ指定できる
    let first = first_target(cx, w.src, "kinesis").map_or(w.dst, |n| n);
    if first.id != w.dst.id {
        let (table, stream, used) = (
            cx.title(&w.src.id),
            cx.title(&w.dst.id),
            cx.title(&first.id),
        );
        out.notice(
            "pending",
            if cx.en {
                format!(
                    "The line from \"{table}\" to \"{stream}\" is not in the code. A table can send its changes to only one Kinesis stream, and \"{used}\" is used."
                )
            } else {
                format!(
                    "「{table}」から「{stream}」への線は、コードに出ていません。テーブルの変更を流せる Kinesis は 1 つだけのためです。「{used}」に流しています。"
                )
            },
            vec![w.edge.id.clone()],
        );
        return;
    }
    // 書きこむ権限は、DynamoDB が自分で用意するロール（サービスにリンクされたロール）が持つ。
    // テンプレートには出ないので、設定を書くテーブルを「権限を書いているリソース」として記録する
    w.permit(
        out,
        w.src,
        vec!["write"],
        &[
            "kinesis:PutRecord",
            "kinesis:PutRecords",
            "kinesis:DescribeStream",
        ],
        &w.a,
    );
    w.tell(out, w.src, "kinesis", att(&w.z, "Arn"), vec![]);
}
