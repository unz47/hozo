//! App Runner（コンテナ）。サービスと、インスタンスロール、イメージを取るためのアクセスロールを出す。
//!
//! ほかの部品から参照できる属性：`!GetAtt {id}.ServiceUrl`（`https://` の付かないドメイン名）、
//! `!GetAtt {id}.ServiceArn`（`!Ref {id}` も同じ ARN）、`!GetAtt {id}.ServiceId`。

use super::Part;
use crate::ir::{Group, Resource, Val, att, list, map, owned, r, s, sub};
use crate::model::Node;
use crate::wire::{Ctx, Out, document};

pub struct Def;

/// App Runner が受けつける CPU と、その CPU で選べるメモリ（MB）。これ以外の組み合わせは作成に失敗する。
const SIZES: [(&str, i64, &[i64]); 4] = [
    ("0.25 vCPU", 256, &[512, 1024]),
    ("0.5 vCPU", 512, &[1024]),
    ("1 vCPU", 1024, &[2048, 3072, 4096]),
    ("2 vCPU", 2048, &[4096, 6144]),
];

/// コンテナが待ち受けるポート（App Runner の初期値と同じ）。
const PORT: &str = "8080";

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Service")
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let id = cx.lid(&n.id);
        let title = cx.title(&n.id);
        let role = cx.role_of(n);
        let access_role = format!("{id}AccessRole");
        let image = format!("{id}Image");

        cx.notice_boxed(n, out);

        // イメージは図からは決まらない
        out.param(
            &image,
            map(vec![
                ("Type", s("String")),
                (
                    "Description",
                    s(
                        "ECR image URI, e.g. 123456789012.dkr.ecr.ap-northeast-1.amazonaws.com/app:latest",
                    ),
                ),
            ]),
        );
        out.notice(
            "adjusted",
            if cx.en {
                format!(
                    "The container image for \"{title}\" is taken through a parameter ({image}), because the diagram does not say which image to run. It is treated as a private ECR image, so a role for pulling it ({access_role}) was added."
                )
            } else {
                format!(
                    "「{title}」のコンテナイメージは、パラメータ（{image}）で受け取る形にしました。どのイメージを動かすかは、図からは決まらないためです。ECR の非公開イメージとして扱い、取り出すためのロール（{access_role}）を足しました。"
                )
            },
            vec![n.id.clone()],
        );
        // App Runner のサービスは、作るとインターネットから届く URL が付く
        out.notice(
            "adjusted",
            if cx.en {
                format!(
                    "\"{title}\" gets a public URL that anyone can reach (port {PORT}). App Runner services are public unless a private endpoint is set up, so check requests inside the app."
                )
            } else {
                format!(
                    "「{title}」には、だれでも届く公開の URL が付きます（ポート {PORT}）。App Runner のサービスは、専用の入口を用意しないかぎり公開になるためです。アプリの中でリクエストを確かめてください。"
                )
            },
            vec![n.id.clone()],
        );

        let (cpu, memory) = size(cx, n, title, out);

        let mut image_config = vec![("Port", s(PORT))];
        let vars: Vec<Val> = cx
            .envs(n)
            .into_iter()
            .map(|(name, value)| {
                // 線の印は、名前と値の組の全体に付けなおす
                let (edge, value) = match value {
                    Val::Owned(edge, inner) => (Some(edge), *inner),
                    other => (None, other),
                };
                let item = map(vec![("Name", s(&name)), ("Value", value)]);
                match edge {
                    Some(edge) => owned(&edge, item),
                    None => item,
                }
            })
            .collect();
        if !vars.is_empty() {
            image_config.push(("RuntimeEnvironmentVariables", list(vars)));
        }
        let props = map(vec![
            (
                "SourceConfiguration",
                map(vec![
                    (
                        "AuthenticationConfiguration",
                        map(vec![("AccessRoleArn", att(&access_role, "Arn"))]),
                    ),
                    (
                        "ImageRepository",
                        map(vec![
                            ("ImageIdentifier", r(&image)),
                            ("ImageRepositoryType", s("ECR")),
                            ("ImageConfiguration", map(image_config)),
                        ]),
                    ),
                ]),
            ),
            (
                "InstanceConfiguration",
                map(vec![
                    ("Cpu", s(&cpu.to_string())),
                    ("Memory", s(&memory.to_string())),
                    ("InstanceRoleArn", att(&role, "Arn")),
                ]),
            ),
        ]);
        out.add(cx.part(n, "AWS::AppRunner::Service", props));

        // インスタンスロール：動いているコンテナが、ほかのリソースを使うときの権限。線のポリシーはここに付く
        out.add(Resource::new(
            &role,
            "AWS::IAM::Role",
            Group::Permission,
            &n.id,
            &if cx.en {
                format!("Instance role for {title}")
            } else {
                format!("{title} のインスタンスロール")
            },
            map(vec![(
                "AssumeRolePolicyDocument",
                trust("tasks.apprunner.amazonaws.com"),
            )]),
        ));
        // アクセスロール：App Runner が、ECR の非公開イメージを取り出すときの権限
        out.add(Resource::new(
            &access_role,
            "AWS::IAM::Role",
            Group::Permission,
            &n.id,
            &if cx.en {
                format!("Role for {title} to pull its image from ECR")
            } else {
                format!("{title} が ECR からイメージを取り出すためのロール")
            },
            map(vec![
                (
                    "AssumeRolePolicyDocument",
                    trust("build.apprunner.amazonaws.com"),
                ),
                (
                    "ManagedPolicyArns",
                    list(vec![sub(
                        "arn:${AWS::Partition}:iam::aws:policy/service-role/AWSAppRunnerServicePolicyForECRAccess",
                    )]),
                ),
            ]),
        ));
    }
}

fn trust(service: &str) -> Val {
    document(vec![map(vec![
        ("Effect", s("Allow")),
        ("Principal", map(vec![("Service", s(service))])),
        ("Action", s("sts:AssumeRole")),
    ])])
}

/// 項目「CPU」「メモリ」を、App Runner が受けつける組み合わせにする。返すのは CPU（単位は 1/1024 vCPU）とメモリ（MB）。
/// メモリが合わないときは、頼まれた量を下回らない、いちばん小さい値にする（それもなければ、その CPU の最大）。
fn size(cx: &Ctx, n: &Node, title: &str, out: &mut Out) -> (i64, i64) {
    let label = n.text("cpu").map(str::trim).unwrap_or(SIZES[0].0);
    let (label, cpu, allowed) = SIZES
        .iter()
        .find(|(name, _, _)| *name == label)
        .copied()
        .unwrap_or(SIZES[0]);
    let asked = n.number("memory", 512, 0, i64::MAX);
    let fit = allowed.iter().copied().find(|m| *m >= asked);
    let memory = fit.unwrap_or(allowed[allowed.len() - 1]);
    if memory != asked {
        let choices: Vec<String> = allowed.iter().map(|m| format!("{m} MB")).collect();
        out.notice(
            "adjusted",
            if cx.en {
                format!(
                    "Changed the memory of \"{title}\" from {asked} MB to {memory} MB. With {label}, App Runner only accepts {}.",
                    choices.join(" or ")
                )
            } else {
                format!(
                    "「{title}」のメモリを {asked} MB から {memory} MB に合わせました。{label} のとき、App Runner が受けつけるのは {} だけのためです。",
                    choices.join("・")
                )
            },
            vec![n.id.clone()],
        );
    }
    (cpu, memory)
}
