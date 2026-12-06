//! Lambda（関数）。関数と、その実行ロールを出す。
//! サブネットの中に置かれたときは、VPC につなぐ設定と、セキュリティグループ（`{id}SecurityGroup`）も出す。
//!
//! 自分に伝えること：
//! - `mount.efs`（マウントするファイルシステム。値の欄は `efs::field` で引く。`depends_on` は、先に要るマウントターゲットとポリシー）

use super::{Part, efs};
use crate::ir::{Group, Resource, Val, att, list, map, owned, r, s, sub};
use crate::model::Node;
use crate::network;
use crate::wire::{Ctx, Out, Wire, document, statement};

pub struct Def;

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Function")
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let id = cx.lid(&n.id);
        let title = cx.title(&n.id);
        let role = cx.role_of(n);
        // サブネットの中にあれば、VPC につなぐ
        let here = network::place(cx, n);
        network::notice_unplaced(cx, n, out);
        let runtime = n.text("runtime").unwrap_or("nodejs22.x");
        let (handler, code) = if runtime.starts_with("nodejs") {
            (
                "index.handler",
                Some("exports.handler = async () => ({ statusCode: 200 });\n"),
            )
        } else if runtime.starts_with("python") {
            (
                "index.handler",
                Some("def handler(event, context):\n    return {\"statusCode\": 200}\n"),
            )
        } else if runtime.starts_with("java") {
            ("example.Handler::handleRequest", None)
        } else {
            ("bootstrap", None)
        };
        let code = match code {
            // 仮のコード。中身は、デプロイの仕組みで差し替える
            Some(text) => map(vec![("ZipFile", Val::Text(text.to_string()))]),
            None => {
                let (bucket, key) = (format!("{id}CodeBucket"), format!("{id}CodeKey"));
                for name in [&bucket, &key] {
                    out.param(name, map(vec![("Type", s("String"))]));
                }
                out.notice(
                    "adjusted",
                    if cx.en {
                        format!(
                            "The code for \"{title}\" is taken from S3 through parameters ({bucket}, {key}). {runtime} code cannot be written inline in the template."
                        )
                    } else {
                        format!(
                            "「{title}」のコードは、S3 の場所をパラメータ（{bucket}、{key}）で受け取る形にしました。{runtime} は、テンプレートにコードを埋めこめないためです。"
                        )
                    },
                    vec![n.id.clone()],
                );
                map(vec![("S3Bucket", r(&bucket)), ("S3Key", r(&key))])
            }
        };
        let mut p = vec![
            ("Runtime", s(runtime)),
            ("Handler", s(handler)),
            ("MemorySize", Val::Num(n.number("memory", 128, 128, 10240))),
            ("Timeout", Val::Num(n.number("timeout", 3, 1, 900))),
            ("Role", att(&role, "Arn")),
            ("Code", code),
        ];
        let vars = cx.envs(n);
        if !vars.is_empty() {
            p.push(("Environment", map(vec![("Variables", Val::Map(vars))])));
        }
        if let Some(here) = &here {
            // 置かれたサブネットだけにつなぐ（ほかのサブネットへ、勝手に広げない）
            let config = map(vec![
                ("SubnetIds", list(vec![r(&here.subnet_id)])),
                (
                    "SecurityGroupIds",
                    list(vec![att(&network::security_group_id(cx, n), "GroupId")]),
                ),
            ]);
            p.push(("VpcConfig", config));
        }
        // ファイルシステム（EFS）。関数がマウントできるのは 1 つだけ。マウントターゲットができてから作る
        let mut depends_on = Vec::new();
        if let Some(f) = cx.facts(n, "mount.efs").into_iter().next()
            && let (Some(arn), Some(path)) = (
                efs::field(&f.value, "AccessPointArn"),
                efs::field(&f.value, "Path"),
            )
        {
            let config = map(vec![("Arn", arn.clone()), ("LocalMountPath", path.clone())]);
            p.push(("FileSystemConfigs", list(vec![owned(&f.edge, config)])));
            depends_on.extend(f.depends_on.iter().cloned());
        }
        out.add(
            cx.part(n, "AWS::Lambda::Function", map(p))
                .after(depends_on),
        );

        let comment = if cx.en {
            format!("Execution role for {title}")
        } else {
            format!("{title} の実行ロール")
        };
        // VPC につなぐ関数は、サブネットにネットワークの口（ENI）を作る権限が要る。ログの権限も、このポリシーに入っている
        let managed = if here.is_some() {
            "arn:${AWS::Partition}:iam::aws:policy/service-role/AWSLambdaVPCAccessExecutionRole"
        } else {
            "arn:${AWS::Partition}:iam::aws:policy/service-role/AWSLambdaBasicExecutionRole"
        };
        let props = map(vec![
            (
                "AssumeRolePolicyDocument",
                document(vec![map(vec![
                    ("Effect", s("Allow")),
                    (
                        "Principal",
                        map(vec![("Service", s("lambda.amazonaws.com"))]),
                    ),
                    ("Action", s("sts:AssumeRole")),
                ])]),
            ),
            ("ManagedPolicyArns", list(vec![sub(managed)])),
        ]);
        out.add(Resource::new(
            &role,
            "AWS::IAM::Role",
            Group::Permission,
            &n.id,
            &comment,
            props,
        ));
        if here.is_some() {
            network::security_group(cx, n, out);
            // 関数は公開の IP アドレスを持てないので、外へ出るには NAT ゲートウェイが要る
            network::notice_no_way_out(cx, n, out, false);
        }
    }

    /// 処理の部品 → 関数：呼び出す権限と、関数の名前。
    fn incoming(&self, _cx: &Ctx, w: &Wire, out: &mut Out) {
        let st = statement(&["lambda:InvokeFunction"], att(&w.z, "Arn"));
        w.policy(out, w.src, vec!["invoke"], vec![st]);
        w.env(out, "FUNCTION_NAME", r(&w.z));
    }
}
