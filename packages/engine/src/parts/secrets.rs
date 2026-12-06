//! Secrets Manager（秘密の値）。
//!
//! 値はテンプレートに書かず、作るときに自動で生成する。
//! 項目「自動で更新」は、更新用の関数が図にないと設定できないので、コードに出さずにお知らせに出す。

use super::Part;
use crate::ir::{Val, map, r};
use crate::model::Node;
use crate::wire::{Ctx, Out, Wire, statement};

pub struct Def;

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Secret")
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let title = cx.title(&n.id);
        // 記号を外すのは、データベースのパスワードなど、記号を受けつけない使い道でもそのまま使えるようにするため
        let props = map(vec![(
            "GenerateSecretString",
            map(vec![
                ("PasswordLength", Val::Num(32)),
                ("ExcludePunctuation", Val::Bool(true)),
            ]),
        )]);
        out.add(cx.part(n, "AWS::SecretsManager::Secret", props));
        out.notice(
            "adjusted",
            if cx.en {
                format!(
                    "The value of \"{title}\" is generated at creation (32 random characters). Secret values are not written in the template, because anyone who can read the template could read them. To store your own value, replace it after creation."
                )
            } else {
                format!(
                    "「{title}」の値は、作るときに自動で生成する形にしました（ランダムな 32 文字）。テンプレートに秘密の値を書くと、テンプレートを読める人に見えてしまうためです。決まった値を入れたいときは、作ったあとに入れかえてください。"
                )
            },
            vec![n.id.clone()],
        );
        if n.flag("rotate", false) {
            out.notice(
                "pending",
                if cx.en {
                    format!(
                        "Automatic rotation for \"{title}\" is not in the code yet. It needs a function that performs the rotation, which the diagram cannot describe yet."
                    )
                } else {
                    format!(
                        "「{title}」の「自動で更新」は、まだコードに出ません。更新を行う関数が要りますが、図ではまだ表せないためです。"
                    )
                },
                vec![n.id.clone()],
            );
        }
    }

    /// 処理の部品 → 秘密の値：値を読む（書く）権限と、秘密の ARN。
    fn incoming(&self, _cx: &Ctx, w: &Wire, out: &mut Out) {
        let mut actions = Vec::new();
        if w.read {
            actions.extend([
                "secretsmanager:GetSecretValue",
                "secretsmanager:DescribeSecret",
            ]);
        }
        if w.write {
            actions.extend([
                "secretsmanager:PutSecretValue",
                "secretsmanager:UpdateSecret",
            ]);
        }
        // `!Ref` が秘密の ARN を返す
        w.policy(out, w.src, w.verbs(), vec![statement(&actions, r(&w.z))]);
        w.env(out, "SECRET_ARN", r(&w.z));
    }
}
