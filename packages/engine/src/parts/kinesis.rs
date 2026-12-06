//! Kinesis（ストリーム）。
//!
//! 自分に伝えることは、いまはない。ほかの部品は、名前を `!Ref`、ARN を `!GetAtt {id}.Arn` で参照する。

use super::Part;
use super::firehose;
use crate::ir::{Group, Val, att, map, r, s};
use crate::model::Node;
use crate::wire::{Ctx, Out, Wire, statement};

pub struct Def;

/// ストリームを読むのに要るアクション（関数のイベントの受け渡し、Firehose の入力元）。
const READ: [&str; 5] = [
    "kinesis:GetRecords",
    "kinesis:GetShardIterator",
    "kinesis:DescribeStream",
    "kinesis:DescribeStreamSummary",
    "kinesis:ListShards",
];

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Stream")
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let mut p = Vec::new();
        if n.text("mode") == Some("プロビジョンド") {
            // プロビジョンドは、シャードの数が必須
            p.push(("ShardCount", Val::Num(1)));
            p.push((
                "StreamModeDetails",
                map(vec![("StreamMode", s("PROVISIONED"))]),
            ));
        } else {
            p.push((
                "StreamModeDetails",
                map(vec![("StreamMode", s("ON_DEMAND"))]),
            ));
        }
        // 保存時の暗号化。AWS が管理する鍵なので、読み書きする側に鍵の権限は足さない
        p.push((
            "StreamEncryption",
            map(vec![
                ("EncryptionType", s("KMS")),
                ("KeyId", s("alias/aws/kinesis")),
            ]),
        ));
        out.add(cx.part(n, "AWS::Kinesis::Stream", map(p)));
    }

    /// 処理の部品 → ストリーム：読み書きの権限と、ストリームの名前。
    fn incoming(&self, _cx: &Ctx, w: &Wire, out: &mut Out) {
        let mut actions = Vec::new();
        if w.read {
            actions.extend([
                "kinesis:GetRecords",
                "kinesis:GetShardIterator",
                "kinesis:DescribeStreamSummary",
                "kinesis:ListShards",
            ]);
        }
        if w.write {
            actions.extend(["kinesis:PutRecord", "kinesis:PutRecords"]);
        }
        let st = statement(&actions, att(&w.z, "Arn"));
        w.policy(out, w.src, w.verbs(), vec![st]);
        w.env(out, "STREAM_NAME", r(&w.z));
    }

    fn outgoing(&self, cx: &Ctx, w: &Wire, out: &mut Out) {
        let (a, z) = (&w.a, &w.z);
        match w.dst.kind.as_str() {
            "lambda" => {
                // ストリーム → 関数：読む権限と、イベントの受け渡し
                let statements = vec![
                    statement(&READ, att(a, "Arn")),
                    // 一覧のアクションは、ストリームを指定できない
                    statement(&["kinesis:ListStreams"], s("*")),
                ];
                let policy_id = w.policy(out, w.dst, vec!["stream"], statements);
                let props = map(vec![
                    ("EventSourceArn", att(a, "Arn")),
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
            }
            "firehose" => {
                // ストリーム → Firehose：Firehose のロールに読む権限を付け、入力元として伝える。
                // Firehose がコードに出ないとき（配信先がない）と、入力元がほかのストリームのときは出さない
                // （お知らせは Firehose の側が出す）
                let is_source = firehose::source(cx, w.dst).is_some_and(|n| n.id == w.src.id);
                if !firehose::ready(cx, w.dst) || !is_source {
                    return;
                }
                let policy_id = w.policy(
                    out,
                    w.dst,
                    vec!["stream"],
                    vec![statement(&READ, att(a, "Arn"))],
                );
                w.tell(out, w.dst, "source.kinesis", att(a, "Arn"), vec![policy_id]);
            }
            _ => {}
        }
    }
}

/// `from` から出ている線のうち、最初の `kind` の相手。相手を 1 つしか持てない設定で使う。
pub(crate) fn first_target<'a>(cx: &Ctx<'a>, from: &Node, kind: &str) -> Option<&'a Node> {
    let mut targets = cx
        .edges()
        .iter()
        .filter(|e| e.source == from.id)
        .filter_map(|e| cx.node(&e.target));
    targets.find(|n| n.kind == kind && cx.lid_of(&n.id).is_some())
}

/// `to` に入る線のうち、最初の `kind` の相手。
pub(crate) fn first_source<'a>(cx: &Ctx<'a>, to: &Node, kind: &str) -> Option<&'a Node> {
    let mut sources = cx
        .edges()
        .iter()
        .filter(|e| e.target == to.id)
        .filter_map(|e| cx.node(&e.source));
    sources.find(|n| n.kind == kind && cx.lid_of(&n.id).is_some())
}
