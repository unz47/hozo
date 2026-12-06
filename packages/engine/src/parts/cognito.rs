//! Cognito（認証）。ユーザープールと、アプリクライアント（`{id}Client`、シークレットなし）を出す。
//!
//! 自分に伝えること：`trigger`（サインアップなどのときに呼ぶ関数。値は関数の ARN）。
//! 呼び出しの許可は、ここの `emit` が出す。

use super::Part;
use crate::ir::{Group, Resource, Val, att, list, map, owned, r, s};
use crate::model::{Node, Permission};
use crate::wire::{Ctx, Out, Wire};

pub struct Def;

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("UserPool")
    }

    fn outgoing(&self, _cx: &Ctx, w: &Wire, out: &mut Out) {
        if w.dst.kind == "lambda" {
            w.tell(out, w.src, "trigger", att(&w.z, "Arn"), vec![]);
        }
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let id = cx.lid(&n.id);
        let title = cx.title(&n.id);
        let en = cx.en;

        let mut p = Vec::new();
        if n.text("signin") != Some("ユーザー名") {
            p.push(("UsernameAttributes", list(vec![s("email")])));
            // 確認のメールを送って、本人のアドレスかを確かめる
            p.push(("AutoVerifiedAttributes", list(vec![s("email")])));
        }
        if n.flag("mfa", false) {
            p.push(("MfaConfiguration", s("ON")));
            // SMS は送信用のロールと費用が要るので、認証アプリ（TOTP）にする
            p.push(("EnabledMfas", list(vec![s("SOFTWARE_TOKEN_MFA")])));
        } else {
            p.push(("MfaConfiguration", s("OFF")));
        }

        // 関数への線：トリガーにする。図では種類を選べないので、最初の 1 本を「登録の確認のあと」にする
        let triggers = cx.facts(n, "trigger");
        if let Some(first) = triggers.first() {
            let func = cx.title(&first.other_node);
            p.push((
                "LambdaConfig",
                map(vec![(
                    "PostConfirmation",
                    owned(&first.edge, first.value.clone()),
                )]),
            ));
            // このユーザープールからの呼び出しだけを許す
            let permission = format!("{id}To{}Permission", first.other);
            out.add(Resource::new(
                &permission,
                "AWS::Lambda::Permission",
                Group::Permission,
                &first.edge,
                &format!("{title} → {func}"),
                map(vec![
                    ("Action", s("lambda:InvokeFunction")),
                    ("FunctionName", first.value.clone()),
                    ("Principal", s("cognito-idp.amazonaws.com")),
                    ("SourceArn", att(id, "Arn")),
                ]),
            ));
            out.permissions.push(Permission {
                edge: first.edge.clone(),
                who: n.id.clone(),
                what: first.other_node.clone(),
                verbs: vec!["invoke"],
                actions: vec!["lambda:InvokeFunction".to_string()],
                resource: permission,
            });
            out.notice(
                "adjusted",
                if en {
                    format!(
                        "\"{title}\" calls \"{func}\" after a user confirms sign-up (PostConfirmation). The diagram does not say when to call it. The function must return the event it received."
                    )
                } else {
                    format!(
                        "「{title}」は、登録の確認のあと（PostConfirmation）に「{func}」を呼ぶようにしました。図からは、いつ呼ぶかが分からないためです。関数は、受け取った event をそのまま返す必要があります。"
                    )
                },
                vec![first.edge.clone()],
            );
            if triggers.len() > 1 {
                out.notice(
                    "pending",
                    if en {
                        format!(
                            "Only \"{func}\" is set as a trigger of \"{title}\". Each kind of trigger takes one function, and the diagram cannot choose the kind yet."
                        )
                    } else {
                        format!(
                            "「{title}」のトリガーにしたのは「{func}」だけです。トリガーは種類ごとに関数 1 つで、図ではまだ種類を選べないためです。"
                        )
                    },
                    triggers[1..].iter().map(|f| f.edge.clone()).collect(),
                );
            }
        }
        out.add(cx.part(n, "AWS::Cognito::UserPool", map(p)));

        out.add(Resource::new(
            &format!("{id}Client"),
            "AWS::Cognito::UserPoolClient",
            Group::Part,
            &n.id,
            &if en {
                format!("App client of {title}")
            } else {
                format!("{title} のアプリクライアント")
            },
            map(vec![
                ("UserPoolId", r(id)),
                // ブラウザやアプリから使う前提。シークレットは持たせない
                ("GenerateSecret", Val::Bool(false)),
                (
                    "ExplicitAuthFlows",
                    list(vec![
                        s("ALLOW_USER_SRP_AUTH"),
                        s("ALLOW_REFRESH_TOKEN_AUTH"),
                    ]),
                ),
                // 「そのユーザーはいません」と答えない（登録の有無を探られないようにする）
                ("PreventUserExistenceErrors", s("ENABLED")),
            ]),
        ));

        out.notice(
            "adjusted",
            if en {
                format!(
                    "Anyone can sign up to \"{title}\" (the Cognito default). To let only administrators add users, set AllowAdminCreateUserOnly to true under AdminCreateUserConfig."
                )
            } else {
                format!(
                    "「{title}」は、だれでも自分で登録できます（Cognito の初期値）。管理者だけが追加できるようにするには、AdminCreateUserConfig の AllowAdminCreateUserOnly を true にします。"
                )
            },
            vec![n.id.clone()],
        );
    }
}
