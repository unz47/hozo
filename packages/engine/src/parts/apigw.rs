//! API Gateway（API）。HTTP API と、既定のステージ（`{id}Stage`、名前は `$default`）を出す。
//!
//! 線は、統合（`{api}To{相手}Integration`）とルート（`{api}To{相手}Route`）になる。
//! ルートは、認証の設定とほかの線を見ないと決まらないので、`emit` でまとめて出す。
//!
//! 自分に伝えること（どちらも、このファイルの `outgoing` が伝える）：
//! - `route`：行き先。値は統合の論理 ID（文字列）
//! - `auth.cognito`：認証に使うユーザープール。値はユーザープールの論理 ID（文字列）

use super::Part;
use crate::ir::{Group, Resource, Val, att, list, map, r, s, sub};
use crate::model::Node;
use crate::wire::{Ctx, Fact, Out, Wire, document, role_id, statement};

pub struct Def;

/// AWS のサービスへじかに渡す線：（統合の種類、許可するアクション、できること）。
fn service(kind: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match kind {
        "sqs" => ("SQS-SendMessage", "sqs:SendMessage", "send"),
        "stepfunctions" => (
            "StepFunctions-StartExecution",
            "states:StartExecution",
            "invoke",
        ),
        "kinesis" => ("Kinesis-PutRecord", "kinesis:PutRecord", "write"),
        _ => return None,
    })
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Api")
    }

    fn outgoing(&self, _cx: &Ctx, w: &Wire, out: &mut Out) {
        let (a, z) = (&w.a, &w.z);
        let kind = w.dst.kind.as_str();
        if kind == "cognito" {
            w.tell(out, w.src, "auth.cognito", s(z), vec![]);
            return;
        }
        let integration = w.id("Integration");
        if kind == "lambda" {
            let props = map(vec![
                ("ApiId", r(a)),
                ("IntegrationType", s("AWS_PROXY")),
                ("IntegrationUri", att(z, "Arn")),
                ("PayloadFormatVersion", s("2.0")),
            ]);
            out.add(w.resource(
                "Integration",
                "AWS::ApiGatewayV2::Integration",
                Group::Wiring,
                props,
            ));
            // この API からの呼び出しだけを許す
            let props = map(vec![
                ("Action", s("lambda:InvokeFunction")),
                ("FunctionName", att(z, "Arn")),
                ("Principal", s("apigateway.amazonaws.com")),
                (
                    "SourceArn",
                    sub(&format!(
                        "arn:${{AWS::Partition}}:execute-api:${{AWS::Region}}:${{AWS::AccountId}}:${{{a}}}/*"
                    )),
                ),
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
            w.tell(out, w.src, "route", s(&integration), vec![]);
            return;
        }
        let Some((subtype, action, verb)) = service(kind) else {
            return;
        };
        // リクエストの本文を、そのまま相手に渡す
        let (target, params) = match kind {
            "sqs" => {
                let mut p = vec![("QueueUrl", r(z)), ("MessageBody", s("$request.body"))];
                if w.dst.flag("fifo", false) {
                    // FIFO のキューは、グループと重複よけの ID がないと受け取らない
                    p.push(("MessageGroupId", s("default")));
                    p.push(("MessageDeduplicationId", s("$context.requestId")));
                }
                (att(z, "Arn"), p)
            }
            "stepfunctions" => (
                r(z),
                vec![("StateMachineArn", r(z)), ("Input", s("$request.body"))],
            ),
            _ => (
                att(z, "Arn"),
                vec![
                    ("StreamName", r(z)),
                    ("Data", s("$request.body")),
                    ("PartitionKey", s("$context.requestId")),
                ],
            ),
        };
        // API のロール（`{id}Role`）に付く。ロールは `emit` で出す
        let policy = w.policy(out, w.src, vec![verb], vec![statement(&[action], target)]);
        let props = map(vec![
            ("ApiId", r(a)),
            ("IntegrationType", s("AWS_PROXY")),
            ("IntegrationSubtype", s(subtype)),
            ("CredentialsArn", att(&api_role(a), "Arn")),
            ("PayloadFormatVersion", s("1.0")),
            ("RequestParameters", map(params)),
        ]);
        out.add(
            w.resource(
                "Integration",
                "AWS::ApiGatewayV2::Integration",
                Group::Wiring,
                props,
            )
            .after(vec![policy]),
        );
        w.tell(out, w.src, "route", s(&integration), vec![]);
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let id = cx.lid(&n.id);
        let title = cx.title(&n.id);
        let en = cx.en;

        let props = map(vec![
            // 名前は、スタックごとに変わるようにする（同じ図を 2 回デプロイしても見分けられる）
            ("Name", sub(&format!("${{AWS::StackName}}-{id}"))),
            ("ProtocolType", s("HTTP")),
        ]);
        out.add(cx.part(n, "AWS::ApiGatewayV2::Api", props));
        let stage = Resource::new(
            &format!("{id}Stage"),
            "AWS::ApiGatewayV2::Stage",
            Group::Part,
            &n.id,
            &if en {
                format!("Default stage of {title}")
            } else {
                format!("{title} の既定のステージ")
            },
            map(vec![
                ("ApiId", r(id)),
                ("StageName", s("$default")),
                ("AutoDeploy", Val::Bool(true)),
            ]),
        );
        out.add(stage);

        if n.text("type") == Some("REST") {
            out.notice(
                "adjusted",
                if en {
                    format!(
                        "\"{title}\" is written as an HTTP API. REST APIs are not in the code yet."
                    )
                } else {
                    format!(
                        "「{title}」は HTTP API として出しました。REST API は、まだコードに出ないためです。"
                    )
                },
                vec![n.id.clone()],
            );
        }

        let routes = cx.facts(n, "route");
        let pools = cx.facts(n, "auth.cognito");
        let setting = n.text("auth").unwrap_or("なし");

        if routes.is_empty() {
            let mut ids = vec![n.id.clone()];
            ids.extend(pools.iter().map(|f| f.edge.clone()));
            out.notice(
                "pending",
                if en {
                    format!(
                        "\"{title}\" has no routes yet. Connect it to Lambda, SQS, Step Functions or Kinesis to add one."
                    )
                } else {
                    format!(
                        "「{title}」には、まだルートがありません。Lambda・SQS・Step Functions・Kinesis のどれかへ線を引くと出ます。"
                    )
                },
                ids,
            );
            return;
        }

        // AWS のサービスへじかに渡す線があれば、API が使うロールを出す
        let direct = |f: &&Fact| cx.node(&f.other_node).is_some_and(|o| o.kind != "lambda");
        if routes.iter().any(direct) {
            let props = map(vec![(
                "AssumeRolePolicyDocument",
                document(vec![map(vec![
                    ("Effect", s("Allow")),
                    (
                        "Principal",
                        map(vec![("Service", s("apigateway.amazonaws.com"))]),
                    ),
                    ("Action", s("sts:AssumeRole")),
                ])]),
            )]);
            out.add(Resource::new(
                &api_role(id),
                "AWS::IAM::Role",
                Group::Permission,
                &n.id,
                &if en {
                    format!("Role {title} uses to pass requests on")
                } else {
                    format!("{title} がリクエストを渡すときのロール")
                },
                props,
            ));
        }

        // 認証。ユーザープールへの線があれば、項目より線を優先する
        let (auth_type, authorizer) = if let Some(first) = pools.first() {
            let pool = &first.other;
            let pool_title = cx.title(&first.other_node);
            let authorizer = format!("{id}To{pool}Authorizer");
            let props = jwt(
                id,
                sub(&format!(
                    "https://cognito-idp.${{AWS::Region}}.${{AWS::URLSuffix}}/${{{pool}}}"
                )),
                // ユーザープールが出すアプリクライアント（`cognito.rs`）
                r(&format!("{pool}Client")),
                &format!("{pool}Jwt"),
            );
            out.add(Resource::new(
                &authorizer,
                "AWS::ApiGatewayV2::Authorizer",
                Group::Permission,
                &first.edge,
                &format!("{title} → {pool_title}"),
                props,
            ));
            if setting != "JWT" {
                out.notice(
                    "adjusted",
                    if en {
                        format!(
                            "Set the authorization of \"{title}\" to JWT, because it is connected to \"{pool_title}\"."
                        )
                    } else {
                        format!(
                            "「{title}」の認証を JWT にしました。「{pool_title}」へ線がつながっているためです。"
                        )
                    },
                    vec![n.id.clone(), first.edge.clone()],
                );
            }
            if pools.len() > 1 {
                out.notice(
                    "pending",
                    if en {
                        format!(
                            "\"{title}\" uses only \"{pool_title}\" for authorization. A route can check against one user pool only."
                        )
                    } else {
                        format!(
                            "「{title}」の認証には「{pool_title}」だけを使いました。1 つのルートで確かめられるユーザープールは 1 つだけのためです。"
                        )
                    },
                    pools[1..].iter().map(|f| f.edge.clone()).collect(),
                );
            }
            ("JWT", Some(authorizer))
        } else if setting == "JWT" {
            // 発行元が図にないので、パラメータで受け取る
            let (issuer, audience) = (format!("{id}JwtIssuer"), format!("{id}JwtAudience"));
            for name in [&issuer, &audience] {
                out.param(name, map(vec![("Type", s("String"))]));
            }
            let authorizer = format!("{id}Authorizer");
            out.add(Resource::new(
                &authorizer,
                "AWS::ApiGatewayV2::Authorizer",
                Group::Permission,
                &n.id,
                &if en {
                    format!("JWT authorizer of {title}")
                } else {
                    format!("{title} の JWT オーソライザー")
                },
                jwt(id, r(&issuer), r(&audience), &format!("{id}Jwt")),
            ));
            out.notice(
                "adjusted",
                if en {
                    format!(
                        "The token issuer and audience for \"{title}\" are taken through parameters ({issuer}, {audience}), because the diagram does not say who issues the tokens. Connect it to Cognito to fill them in."
                    )
                } else {
                    format!(
                        "「{title}」のトークンの発行元と宛先は、パラメータ（{issuer}、{audience}）で受け取る形にしました。図からは発行元が分からないためです。Cognito へ線を引くと、自動で入ります。"
                    )
                },
                vec![n.id.clone()],
            );
            ("JWT", Some(authorizer))
        } else if setting == "IAM" {
            ("AWS_IAM", None)
        } else {
            out.notice(
                "adjusted",
                if en {
                    format!(
                        "\"{title}\" has no authorization, so anyone who knows the URL can call it. To restrict it, set Authorization to IAM or JWT, or connect it to Cognito."
                    )
                } else {
                    format!(
                        "「{title}」は認証なしで、URL を知っていればだれでも呼べます。絞るには、認証を IAM か JWT にするか、Cognito へ線を引きます。"
                    )
                },
                vec![n.id.clone()],
            );
            ("NONE", None)
        };

        // ルート。図に経路がないので、関数が 1 つならすべてをそこへ、ほかは相手ごとの経路にする
        let lambdas = routes.iter().filter(|f| !direct(f)).count();
        let mut keys = Vec::new();
        for f in &routes {
            let path = f.other.to_lowercase();
            let key = if direct(f) {
                format!("POST /{path}")
            } else if lambdas == 1 {
                "$default".to_string()
            } else {
                format!("ANY /{path}")
            };
            let Val::Str(integration) = &f.value else {
                continue;
            };
            let mut p = vec![
                ("ApiId", r(id)),
                ("RouteKey", s(&key)),
                ("Target", sub(&format!("integrations/${{{integration}}}"))),
                ("AuthorizationType", s(auth_type)),
            ];
            if let Some(authorizer) = &authorizer {
                p.push(("AuthorizerId", r(authorizer)));
            }
            out.add(Resource::new(
                &format!("{id}To{}Route", f.other),
                "AWS::ApiGatewayV2::Route",
                Group::Wiring,
                &f.edge,
                &format!("{title} → {}", cx.title(&f.other_node)),
                map(p),
            ));
            if key != "$default" {
                keys.push((key, f));
            }
        }
        if !keys.is_empty() {
            let sep = if en { ", " } else { "、" };
            let listed: Vec<String> = keys
                .iter()
                .map(|(key, f)| {
                    let to = cx.title(&f.other_node);
                    if en {
                        format!("{key} for \"{to}\"")
                    } else {
                        format!("「{to}」は {key}")
                    }
                })
                .collect();
            let mut ids = vec![n.id.clone()];
            ids.extend(keys.iter().map(|(_, f)| f.edge.clone()));
            out.notice(
                "adjusted",
                if en {
                    format!(
                        "Chose the routes of \"{title}\": {}. The diagram does not carry methods and paths.",
                        listed.join(sep)
                    )
                } else {
                    format!(
                        "「{title}」のルートを決めました：{}。図にはメソッドと経路がないためです。",
                        listed.join(sep)
                    )
                },
                ids,
            );
        }
    }
}

/// API がサービスへ渡すときのロールの論理 ID。`w.policy` のポリシーが付く先と同じ。
fn api_role(id: &str) -> String {
    role_id("apigw", id)
}

/// JWT オーソライザーの中身。
fn jwt(api: &str, issuer: Val, audience: Val, name: &str) -> Val {
    map(vec![
        ("ApiId", r(api)),
        ("Name", s(name)),
        ("AuthorizerType", s("JWT")),
        (
            "IdentitySource",
            list(vec![s("$request.header.Authorization")]),
        ),
        (
            "JwtConfiguration",
            map(vec![("Issuer", issuer), ("Audience", list(vec![audience]))]),
        ),
    ])
}
