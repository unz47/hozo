//! SES（メール）。ドメインの ID（送信元）と、受信のルールを出す。
//!
//! 自分に伝えること：`receive`（受け取ったメールの渡し先。値は受信ルールのアクション 1 つ、
//! `depends_on` は先に要る相手側の許可）。
//!
//! ほかの部品との約束：
//! - ses → sns の許可は、トピックのポリシーをトピックごとに 1 つにまとめる決まりなので、
//!   自分では出さずに `sns::allow_publish` を呼ぶ（返り値は `{Topic}Policy` の論理 ID）
//! - ses → s3 の許可も、バケットポリシーをバケットごとに 1 つにまとめる決まりなので、
//!   `w.allow` でステートメントを足す（返り値は `{Bucket}Policy` の論理 ID）

use super::{Part, sns};
use crate::ir::{Group, Resource, Val, att, list, map, owned, r, s, sub};
use crate::model::Node;
use crate::wire::{Ctx, Out, Wire, statement};

pub struct Def;

/// ドメインの欄。空か初期値のままなら `None`。
fn domain(n: &Node) -> Option<&str> {
    n.text("domain")
        .map(str::trim)
        .filter(|d| !d.is_empty() && *d != "example.com")
}

/// 同じドメインを使っている、先に置かれた SES。ドメインの ID は、1 つのドメインに 1 つしか作れない。
fn taken_by<'a>(cx: &Ctx<'a>, n: &Node) -> Option<&'a Node> {
    let name = domain(n)?;
    let earlier = cx.nodes().iter().take_while(|o| o.id != n.id);
    let mut same = earlier
        .filter(|o| o.kind == "ses")
        .filter(|o| domain(o).is_some_and(|d| d.eq_ignore_ascii_case(name)));
    same.next()
}

/// ドメインを受け取るパラメータの名前。
fn domain_param(lid: &str) -> String {
    format!("{lid}Domain")
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Identity")
    }

    /// 同じドメインの SES が先にあるときは、出さない。
    fn emits(&self, cx: &Ctx, n: &Node) -> bool {
        taken_by(cx, n).is_none()
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let id = cx.lid(&n.id);
        let title = cx.title(&n.id);
        if let Some(first) = taken_by(cx, n) {
            let (used, name) = (cx.title(&first.id), domain(n).unwrap_or(""));
            out.notice(
                "pending",
                if cx.en {
                    format!(
                        "\"{title}\" is not in the code. It has the same domain ({name}) as \"{used}\", and a domain can have only one identity. Use \"{used}\" for both, or change the domain."
                    )
                } else {
                    format!(
                        "「{title}」は、コードに出していません。「{used}」と同じドメイン（{name}）で、1 つのドメインに作れる ID は 1 つだけのためです。「{used}」にまとめるか、ドメインを変えると出ます。"
                    )
                },
                [vec![n.id.clone()], cx.line_ids(n)].concat(),
            );
            return;
        }
        let name = match domain(n) {
            Some(d) => s(d),
            None => {
                // example.com は自分のドメインではないので、確認が終わらず送信も受信もできない
                let param = domain_param(id);
                out.param(&param, map(vec![("Type", s("String"))]));
                out.notice(
                    "adjusted",
                    if cx.en {
                        format!(
                            "The domain of \"{title}\" is taken from a parameter ({param}). The field is empty or still example.com, and SES can only send from a domain you own."
                        )
                    } else {
                        format!(
                            "「{title}」のドメインは、パラメータ（{param}）で受け取る形にしました。欄が空か example.com のままで、SES は自分の持っているドメインからしか送れないためです。"
                        )
                    },
                    vec![n.id.clone()],
                );
                r(&param)
            }
        };
        out.add(cx.part(
            n,
            "AWS::SES::EmailIdentity",
            map(vec![("EmailIdentity", name.clone())]),
        ));
        out.notice(
            "pending",
            if cx.en {
                format!(
                    "The DNS records that prove you own the domain of \"{title}\" (DKIM) are not in the code yet. SES cannot send until they are added to the domain."
                )
            } else {
                format!(
                    "「{title}」のドメインが自分のものだと確かめる DNS レコード（DKIM）は、まだコードに出ません。ドメインに足すまで、SES からは送れません。"
                )
            },
            vec![n.id.clone()],
        );

        // 受信：ルールセットと、ルール 1 つ。渡し先はアクションとして並べる
        let targets = cx.facts(n, "receive");
        if targets.is_empty() {
            return;
        }
        let mut depends_on = Vec::new();
        let mut ids = vec![n.id.clone()];
        let actions = targets
            .iter()
            .map(|f| {
                depends_on.extend(f.depends_on.iter().cloned());
                ids.push(f.edge.clone());
                owned(&f.edge, f.value.clone())
            })
            .collect();
        let set = format!("{id}RuleSet");
        let comment = if cx.en {
            format!("Receiving rules for {title}")
        } else {
            format!("{title} の受信ルール")
        };
        out.add(Resource::new(
            &set,
            "AWS::SES::ReceiptRuleSet",
            Group::Wiring,
            &n.id,
            &comment,
            map(vec![]),
        ));
        let rule = map(vec![
            ("Enabled", Val::Bool(true)),
            ("ScanEnabled", Val::Bool(true)),
            ("Recipients", list(vec![name])),
            ("Actions", list(actions)),
        ]);
        // SES は、ルールを作るときに渡し先へ書けるかを確かめる。許可が先に要る
        out.add(
            Resource::new(
                &format!("{id}Rule"),
                "AWS::SES::ReceiptRule",
                Group::Wiring,
                &n.id,
                &comment,
                map(vec![("RuleSetName", r(&set)), ("Rule", rule)]),
            )
            .after(depends_on),
        );
        out.notice(
            "pending",
            if cx.en {
                format!(
                    "To receive mail with \"{title}\", activate the rule set after creation and point the domain's MX record at SES. Neither is in the code: CloudFormation cannot activate a rule set, and only one can be active per region. SES receives mail only in some regions."
                )
            } else {
                format!(
                    "「{title}」でメールを受け取るには、作ったあとにルールセットを有効にし、ドメインの MX レコードを SES に向けてください。どちらもコードには出ません。CloudFormation ではルールセットを有効にできず、有効にできるのはリージョンに 1 つだけのためです。SES の受信は、使えるリージョンが限られます。"
                )
            },
            ids,
        );
    }

    /// 処理の部品 → SES：このドメインから送る権限と、ドメインの名前。
    fn incoming(&self, _cx: &Ctx, w: &Wire, out: &mut Out) {
        let z = &w.z;
        // `!Ref` がドメインの名前を返す
        let identity = sub(&format!(
            "arn:${{AWS::Partition}}:ses:${{AWS::Region}}:${{AWS::AccountId}}:identity/${{{z}}}"
        ));
        let st = statement(&["ses:SendEmail", "ses:SendRawEmail"], identity);
        w.policy(out, w.src, vec!["send"], vec![st]);
        w.env(out, "SES_IDENTITY", r(z));
    }

    /// SES → バケット・トピック・関数：受け取ったメールを渡す。相手側に SES からの許可を足す。
    fn outgoing(&self, cx: &Ctx, w: &Wire, out: &mut Out) {
        // 自分が出ないときは、線も出さない（お知らせは `emit` が出す）
        if !cx.emits(w.src) {
            return;
        }
        let z = &w.z;
        // 受信ルールの ARN で絞ると、ルールと許可が待ちあいになる。アカウントで絞る
        let account = map(vec![(
            "StringEquals",
            map(vec![("aws:SourceAccount", r("AWS::AccountId"))]),
        )]);
        let (action, permission) = match w.dst.kind.as_str() {
            "s3" => {
                let st = map(vec![
                    ("Effect", s("Allow")),
                    ("Principal", map(vec![("Service", s("ses.amazonaws.com"))])),
                    ("Action", s("s3:PutObject")),
                    ("Resource", sub(&format!("${{{z}.Arn}}/*"))),
                    ("Condition", account),
                ]);
                // 許可はバケットの側で 1 つにまとめて出す
                let id = w.allow(out, w.dst, w.src, vec!["write"], &["s3:PutObject"], st);
                (map(vec![("BucketName", r(z))]), id)
            }
            "sns" => {
                if sns::is_fifo(w.dst) {
                    let line = &w.comment;
                    out.notice(
                        "pending",
                        if cx.en {
                            format!(
                                "The line \"{line}\" is not in the code. SES cannot publish to a FIFO topic. Turn FIFO off on the topic."
                            )
                        } else {
                            format!(
                                "「{line}」の線は、コードに出ません。SES は、FIFO のトピックへは発行できないためです。トピックの FIFO を外すと出ます。"
                            )
                        },
                        vec![w.edge.id.clone()],
                    );
                    return;
                }
                // トピックのポリシーは sns.rs が 1 つにまとめる
                let id = sns::allow_publish(cx, w, out, w.dst, w.src, "ses.amazonaws.com");
                // `!Ref` がトピックの ARN を返す
                (map(vec![("TopicArn", r(z))]), id)
            }
            "lambda" => {
                let props = map(vec![
                    ("Action", s("lambda:InvokeFunction")),
                    ("FunctionName", att(z, "Arn")),
                    ("Principal", s("ses.amazonaws.com")),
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
                // Event：関数の終わりを待たずに、次のアクションへ進む
                let call = map(vec![
                    ("FunctionArn", att(z, "Arn")),
                    ("InvocationType", s("Event")),
                ]);
                (call, id)
            }
            _ => return,
        };
        let key = match w.dst.kind.as_str() {
            "s3" => "S3Action",
            "sns" => "SNSAction",
            _ => "LambdaAction",
        };
        w.tell(
            out,
            w.src,
            "receive",
            map(vec![(key, action)]),
            vec![permission],
        );
    }
}
