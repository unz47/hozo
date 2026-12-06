//! EventBridge（イベント）。
//!
//! 種類が「イベント」のときは、専用のイベントバスを出す。出ていく線は、そのバスのルールになる。
//! 種類が「スケジュール」のときは、バスを出さない。出ていく線は、決まった間隔で動くルールになる
//! （間隔で動くルールは、既定のバスにしか置けないため）。
//!
//! 自分に伝えること：`rule`（この部品から出たルールがある。値は使わない）。
//!
//! 相手を動かす権限は、Lambda だけは呼び出し許可、それ以外はルールに持たせるロールにしている。
//! キューやトピックのポリシーは 1 つしか持てず、線ごとに出すと上書きしあうため。

use super::Part;
use crate::ir::{Group, Resource, Val, att, list, map, r, s, sub};
use crate::model::{Edge, Node};
use crate::wire::{Ctx, Out, Wire, document, statement};

pub struct Def;

/// 間隔の項目（`schedule`）がないときの値。
const EVERY: &str = "rate(1 day)";

/// 種類が「スケジュール」か。このときはバスがないので、イベントを送る線は出せない。
pub fn is_schedule(n: &Node) -> bool {
    n.text("kind") == Some("スケジュール")
}

/// スケジュールへイベントを送る線の、お知らせ。
fn skip_schedule(cx: &Ctx, e: &Edge, out: &mut Out) {
    let (a, z) = (cx.title(&e.source), cx.title(&e.target));
    out.notice(
        "pending",
        if cx.en {
            format!(
                "The line from \"{a}\" to \"{z}\" is not in the code. \"{z}\" is a schedule, which has no bus to receive events. Change its kind to event."
            )
        } else {
            format!(
                "「{a}」から「{z}」への線は、コードに出していません。「{z}」はスケジュールで、イベントを受け取るバスがないためです。種類を「イベント」にすると出ます。"
            )
        },
        vec![e.id.clone()],
    );
}

/// ルールが相手を動かすときに使うロール（`{source}To{target}Role`）。
/// ルールの ARN で絞るとルールと待ちあいになるので、アカウントで絞る。
pub fn role(w: &Wire, actions: &[&str], resource: Val) -> Resource {
    let props = map(vec![
        (
            "AssumeRolePolicyDocument",
            document(vec![map(vec![
                ("Effect", s("Allow")),
                (
                    "Principal",
                    map(vec![("Service", s("events.amazonaws.com"))]),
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
        ),
        (
            "Policies",
            list(vec![map(vec![
                ("PolicyName", s(&w.id(""))),
                (
                    "PolicyDocument",
                    document(vec![statement(actions, resource)]),
                ),
            ])]),
        ),
    ]);
    w.resource("Role", "AWS::IAM::Role", Group::Permission, props)
}

fn schedule_of(n: &Node) -> &str {
    n.text("schedule")
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or(EVERY)
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Bus")
    }

    /// スケジュールは、バスを出さない（出ていく線は、バスを指さないルールになるので出る）。
    fn emits(&self, _cx: &Ctx, n: &Node) -> bool {
        !is_schedule(n)
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let id = cx.lid(&n.id);
        let title = cx.title(&n.id);
        let rules = cx.facts(n, "rule");
        let mut ids = vec![n.id.clone()];
        ids.extend(rules.iter().map(|f| f.edge.clone()));
        if is_schedule(n) {
            // イベントを送ってくる線は、どの部品からのものも出ない
            for e in cx.lines_into(n) {
                skip_schedule(cx, e, out);
            }
            if rules.is_empty() {
                out.notice(
                    "pending",
                    if cx.en {
                        format!(
                            "\"{title}\" is a schedule with nothing to run. Connect it to what it should run (a function, for example)."
                        )
                    } else {
                        format!(
                            "「{title}」はスケジュールですが、動かす相手がありません。動かす相手（関数など）につなぐと、コードに出ます。"
                        )
                    },
                    ids,
                );
            } else if n.text("schedule").is_none() {
                out.notice(
                    "adjusted",
                    if cx.en {
                        format!(
                            "Set \"{title}\" to run once a day ({EVERY}). The interval is not chosen in the diagram, so change ScheduleExpression in the code."
                        )
                    } else {
                        format!(
                            "「{title}」は、1 日に 1 回（{EVERY}）動くようにしました。間隔は図で選べないので、コードの ScheduleExpression を書きかえてください。"
                        )
                    },
                    ids,
                );
            }
            return;
        }
        // バスには名前が要る。スタックごとに別の名前になるようにする
        let props = map(vec![("Name", sub(&format!("${{AWS::StackName}}-{id}")))]);
        out.add(cx.part(n, "AWS::Events::EventBus", props));
        if !rules.is_empty() {
            out.notice(
                "adjusted",
                if cx.en {
                    format!(
                        "Every event that reaches \"{title}\" is passed on to what it is connected to. The condition is not chosen in the diagram, so narrow EventPattern in the code."
                    )
                } else {
                    format!(
                        "「{title}」に届いたイベントは、すべて、つないだ相手に渡すようにしました。条件は図で選べないので、絞るときはコードの EventPattern を書きかえてください。"
                    )
                },
                ids,
            );
        }
    }

    /// 処理の部品 → バス：イベントを送る権限と、バスの名前。
    fn incoming(&self, _cx: &Ctx, w: &Wire, out: &mut Out) {
        let st = statement(&["events:PutEvents"], att(&w.z, "Arn"));
        w.policy(out, w.src, vec!["send"], vec![st]);
        // バスの `Ref` は名前を返す
        w.env(out, "EVENT_BUS_NAME", r(&w.z));
    }

    fn outgoing(&self, cx: &Ctx, w: &Wire, out: &mut Out) {
        let (a, z) = (&w.a, &w.z);
        // 相手の ARN、できること、ロールに持たせるアクション（Lambda は呼び出し許可を使うので空）
        let (arn, verb, actions): (Val, &'static str, &[&str]) = match w.dst.kind.as_str() {
            "lambda" => (att(z, "Arn"), "invoke", &[]),
            "sqs" => (att(z, "Arn"), "send", &["sqs:SendMessage"]),
            "sns" => (r(z), "send", &["sns:Publish"]),
            "stepfunctions" => (r(z), "invoke", &["states:StartExecution"]),
            "kinesis" => (att(z, "Arn"), "send", &["kinesis:PutRecord"]),
            "firehose" => (
                att(z, "Arn"),
                "send",
                &["firehose:PutRecord", "firehose:PutRecordBatch"],
            ),
            _ => return,
        };
        // 入力元が Kinesis の Firehose へは、直接送れない（お知らせは Firehose の側が出す）
        if w.dst.kind == "firehose" && !super::firehose::accepts_put(cx, w.dst) {
            return;
        }
        if w.dst.kind == "sns" && super::sns::is_fifo(w.dst) {
            let (from, to) = (cx.title(&w.src.id), cx.title(&w.dst.id));
            out.notice(
                "pending",
                if cx.en {
                    format!(
                        "The line from \"{from}\" to \"{to}\" is not in the code. A rule cannot set the message group that a FIFO topic needs."
                    )
                } else {
                    format!(
                        "「{from}」から「{to}」への線は、コードに出していません。FIFO のトピックに要るメッセージのグループを、ルールからは指定できないためです。"
                    )
                },
                vec![w.edge.id.clone()],
            );
            return;
        }

        let rule_id = w.id("Rule");
        let mut target = vec![("Id", s(z)), ("Arn", arn.clone())];
        if w.dst.kind == "sqs" && w.dst.flag("fifo", false) {
            // FIFO のキューは、グループの指定がないと受け取らない
            target.push(("SqsParameters", map(vec![("MessageGroupId", s(a))])));
        }
        if actions.is_empty() {
            let props = map(vec![
                ("Action", s("lambda:InvokeFunction")),
                ("FunctionName", arn),
                ("Principal", s("events.amazonaws.com")),
                ("SourceArn", att(&rule_id, "Arn")),
            ]);
            let res = w.resource(
                "Permission",
                "AWS::Lambda::Permission",
                Group::Permission,
                props,
            );
            w.permit(out, w.src, vec![verb], &["lambda:InvokeFunction"], &res.id);
            out.add(res);
        } else {
            let res = role(w, actions, arn);
            target.push(("RoleArn", att(&res.id, "Arn")));
            w.permit(out, w.src, vec![verb], actions, &res.id);
            out.add(res);
        }

        let mut p = if is_schedule(w.src) {
            vec![("ScheduleExpression", s(schedule_of(w.src)))]
        } else {
            vec![
                ("EventBusName", r(a)),
                // 空の前方一致は、すべてのイベントに合う
                (
                    "EventPattern",
                    map(vec![("source", list(vec![map(vec![("prefix", s(""))])]))]),
                ),
            ]
        };
        p.push(("Targets", list(vec![map(target)])));
        out.add(w.resource("Rule", "AWS::Events::Rule", Group::Wiring, map(p)));
        w.tell(out, w.src, "rule", Val::Bool(true), vec![]);
    }
}
