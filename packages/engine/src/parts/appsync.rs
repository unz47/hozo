//! AppSync（GraphQL）。API と、仮のスキーマ、データソースまでを出す。
//!
//! スキーマとリゾルバーは図からは決められない。スキーマは仮のものを入れ、リゾルバーは出さない
//! （利用者が書きかえる・足す前提で、お知らせに出す）。
//!
//! データベース（rds）をデータソースにできるのは、Aurora の Data API を通すときだけ。AppSync は VPC の中へは入れないが、
//! Data API は AWS の入口を通るので届く。条件（`rds::data_api`）がそろわないときは、線を出さずに知らせる。
//! OpenSearch は、VPC の中のドメインをデータソースにできないので、線を出さずに知らせる。
//!
//! 相手（rds）に伝えること：
//! - `data-api`（Data API を使う。クラスターに `EnableHttpEndpoint: true` を入れてもらう。値は `true`）
//!
//! 自分に伝えること：
//! - `datasource`（データソースになる線がある。API がデータを取りにいくときのロールを出す）
//! - `auth.cognito`（認証に使うユーザープール。値はプールの ID）

use super::Part;
use super::rds::{self, NoDataApi};
use crate::ir::{Group, Resource, Val, att, list, map, owned, r, s, sub};
use crate::model::Node;
use crate::wire::{Ctx, Out, Wire, document, role_id, statement};

pub struct Def;

/// 仮のスキーマ。GraphQL は Query が 1 つもないと作れない。
const SCHEMA: &str = "type Query {\n  hello: String\n}\n";

fn pool_config(pool: &Val, primary: bool) -> Val {
    let mut p = vec![
        ("UserPoolId", pool.clone()),
        ("AwsRegion", r("AWS::Region")),
    ];
    // 主な認証のときだけ要る欄。サインインした人は通す
    if primary {
        p.push(("DefaultAction", s("ALLOW")));
    }
    map(p)
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("GraphqlApi")
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let id = cx.lid(&n.id);
        let title = cx.title(&n.id);
        let ids = || vec![n.id.clone()];
        let pools = cx.facts(n, "auth.cognito");
        let mut pools = pools
            .iter()
            .map(|f| (f.edge.as_str(), &f.value, f.other_node.as_str()));

        // 名前は必須。スタックごとに変わる名前にして、同じテンプレートを 2 回使ってもぶつからないようにする
        let mut p = vec![("Name", sub(&format!("${{AWS::StackName}}-{id}")))];
        let mut api_key = false;
        match n.text("auth") {
            Some("Cognito") => match pools.next() {
                Some((edge, pool, _)) => {
                    p.push(("AuthenticationType", s("AMAZON_COGNITO_USER_POOLS")));
                    p.push(("UserPoolConfig", owned(edge, pool_config(pool, true))));
                }
                None => {
                    // 認証なしの入口にはしない。閉じた側（IAM）に倒す
                    p.push(("AuthenticationType", s("AWS_IAM")));
                    out.notice(
                        "adjusted",
                        if cx.en {
                            format!(
                                "\"{title}\" uses IAM authentication for now. Cognito is selected, but no Cognito is connected. Draw a line from \"{title}\" to a Cognito and it switches to that user pool."
                            )
                        } else {
                            format!(
                                "「{title}」の認証は、いまは IAM にしています。Cognito が選ばれていますが、Cognito がつながっていないためです。「{title}」から Cognito へ線を引くと、そのユーザープールでの認証になります。"
                            )
                        },
                        ids(),
                    );
                }
            },
            Some("IAM") => p.push(("AuthenticationType", s("AWS_IAM"))),
            _ => {
                p.push(("AuthenticationType", s("API_KEY")));
                api_key = true;
            }
        }
        // 残りのユーザープール（認証が Cognito 以外のときは、すべて）は、追加の認証として足す
        let mut extra = Vec::new();
        for (edge, pool, node) in pools {
            extra.push(owned(
                edge,
                map(vec![
                    ("AuthenticationType", s("AMAZON_COGNITO_USER_POOLS")),
                    ("UserPoolConfig", pool_config(pool, false)),
                ]),
            ));
            let pool_title = cx.title(node);
            out.notice(
                "adjusted",
                if cx.en {
                    format!(
                        "Added \"{pool_title}\" to \"{title}\" as an additional way to authenticate, because the two are connected. The main authentication stays as selected."
                    )
                } else {
                    format!(
                        "「{title}」に、「{pool_title}」での認証を追加の認証として足しました。線でつながっているためです。主な認証は、選ばれているもののままです。"
                    )
                },
                vec![n.id.clone(), node.to_string(), edge.to_string()],
            );
        }
        if !extra.is_empty() {
            p.push(("AdditionalAuthenticationProviders", list(extra)));
        }
        out.add(cx.part(n, "AWS::AppSync::GraphQLApi", map(p)));

        let comment = if cx.en {
            format!("Placeholder schema for {title}")
        } else {
            format!("{title} の仮のスキーマ")
        };
        out.add(Resource::new(
            &format!("{id}Schema"),
            "AWS::AppSync::GraphQLSchema",
            Group::Part,
            &n.id,
            &comment,
            map(vec![
                ("ApiId", att(id, "ApiId")),
                ("Definition", Val::Text(SCHEMA.to_string())),
            ]),
        ));
        out.notice(
            "adjusted",
            if cx.en {
                format!(
                    "\"{title}\" has a placeholder schema ({id}Schema) and no resolvers. They cannot be decided from the diagram. Replace the schema with your own and add resolvers before use."
                )
            } else {
                format!(
                    "「{title}」には仮のスキーマ（{id}Schema）を入れ、リゾルバーは出していません。図からは決められないためです。使う前に、スキーマを書きかえて、リゾルバーを足してください。"
                )
            },
            ids(),
        );

        if api_key {
            let comment = if cx.en {
                format!("API key for {title}")
            } else {
                format!("{title} の API キー")
            };
            out.add(Resource::new(
                &format!("{id}ApiKey"),
                "AWS::AppSync::ApiKey",
                Group::Permission,
                &n.id,
                &comment,
                map(vec![("ApiId", att(id, "ApiId"))]),
            ));
            out.notice(
                "adjusted",
                if cx.en {
                    format!(
                        "Added an API key ({id}ApiKey) to \"{title}\", because API key authentication needs one. Anyone who has the key can call the API, and the key expires 7 days after creation. For anything beyond a trial, choose IAM or Cognito."
                    )
                } else {
                    format!(
                        "「{title}」に API キー（{id}ApiKey）を足しました。API キーでの認証には、キーが要るためです。キーを知っている人はだれでも呼べて、キーは作ってから 7 日で切れます。試すとき以外は、IAM か Cognito を選んでください。"
                    )
                },
                ids(),
            );
        }

        // データソースがあるときだけ、API がデータを取りにいくときのロールを出す
        if cx.facts(n, "datasource").is_empty() {
            return;
        }
        let comment = if cx.en {
            format!("Role {title} uses to reach its data sources")
        } else {
            format!("{title} がデータソースを使うときのロール")
        };
        let trust = map(vec![
            ("Effect", s("Allow")),
            (
                "Principal",
                map(vec![("Service", s("appsync.amazonaws.com"))]),
            ),
            ("Action", s("sts:AssumeRole")),
            // ほかのアカウントの API から使われないようにする
            (
                "Condition",
                map(vec![(
                    "StringEquals",
                    map(vec![("aws:SourceAccount", r("AWS::AccountId"))]),
                )]),
            ),
        ]);
        out.add(Resource::new(
            &role(id),
            "AWS::IAM::Role",
            Group::Permission,
            &n.id,
            &comment,
            map(vec![("AssumeRolePolicyDocument", document(vec![trust]))]),
        ));
    }

    /// AppSync → 関数・テーブル・データベース：データソースと、それを使う権限。→ Cognito：認証に使う。
    fn outgoing(&self, cx: &Ctx, w: &Wire, out: &mut Out) {
        let (a, z) = (&w.a, &w.z);
        let (typ, config, verbs, statements) = match w.dst.kind.as_str() {
            "lambda" => (
                "AWS_LAMBDA",
                (
                    "LambdaConfig",
                    map(vec![("LambdaFunctionArn", att(z, "Arn"))]),
                ),
                vec!["invoke"],
                vec![statement(&["lambda:InvokeFunction"], att(z, "Arn"))],
            ),
            "dynamodb" => {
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
                (
                    "AMAZON_DYNAMODB",
                    (
                        "DynamoDBConfig",
                        map(vec![("TableName", r(z)), ("AwsRegion", r("AWS::Region"))]),
                    ),
                    w.verbs(),
                    vec![statement(&actions, target)],
                )
            }
            "rds" => {
                if let Err(why) = rds::data_api(w.dst) {
                    return notice_no_data_api(cx, w, out, why);
                }
                // 資格情報は、データベースが Secrets Manager で管理しているもの（`ManageMasterUserPassword`）を使う
                let secret = rds::secret_arn(z);
                let cluster = att(z, "DBClusterArn");
                let config = map(vec![
                    ("RelationalDatabaseSourceType", s("RDS_HTTP_ENDPOINT")),
                    (
                        "RdsHttpEndpointConfig",
                        map(vec![
                            ("AwsRegion", r("AWS::Region")),
                            ("DbClusterIdentifier", cluster.clone()),
                            ("AwsSecretStoreArn", secret.clone()),
                        ]),
                    ),
                ]);
                // データベースに、Data API を有効にしてもらう
                w.tell(out, w.dst, "data-api", Val::Bool(true), vec![]);
                (
                    "RELATIONAL_DATABASE",
                    ("RelationalDatabaseConfig", config),
                    // SQL を送る入口は 1 つで、読むだけ・書くだけを IAM では分けられない
                    w.verbs(),
                    vec![
                        statement(&["rds-data:ExecuteStatement"], cluster),
                        statement(&["secretsmanager:GetSecretValue"], secret),
                    ],
                )
            }
            "opensearch" => {
                let (api, domain) = (cx.title(&w.src.id), cx.title(&w.dst.id));
                out.notice(
                    "pending",
                    if cx.en {
                        format!(
                            "The line from \"{api}\" to \"{domain}\" is not in the code. AppSync cannot use an OpenSearch domain inside a VPC as a data source. Put a function between them (\"{api}\" → function → \"{domain}\") and place the function in a subnet of the same VPC."
                        )
                    } else {
                        format!(
                            "「{api}」から「{domain}」への線は、コードに出していません。AppSync は、VPC の中の OpenSearch をデータソースにできないためです。あいだに関数を置き（「{api}」→ 関数 →「{domain}」）、関数を同じ VPC のサブネットの中に置いてください。"
                        )
                    },
                    vec![w.edge.id.clone()],
                );
                return;
            }
            "cognito" => {
                // 権限は要らない。`!Ref` がプールの ID を返す
                w.tell(out, w.src, "auth.cognito", r(z), vec![]);
                return;
            }
            _ => return,
        };
        // ロールは `{API}Role`（`w.policy` が付ける先と同じ）
        let policy_id = w.policy(out, w.src, verbs, statements);
        let props = map(vec![
            ("ApiId", att(a, "ApiId")),
            // 名前に使えるのは英数字と _ だけ。相手の論理 ID をそのまま使う
            ("Name", s(z)),
            ("Type", s(typ)),
            ("ServiceRoleArn", att(&role(a), "Arn")),
            config,
        ]);
        // 権限が付く前にリゾルバーから使うと失敗するので、ポリシーを待つ
        out.add(
            w.resource(
                "DataSource",
                "AWS::AppSync::DataSource",
                Group::Wiring,
                props,
            )
            .after(vec![policy_id]),
        );
        w.tell(out, w.src, "datasource", Val::Bool(true), vec![]);
    }
}

fn notice_no_data_api(cx: &Ctx, w: &Wire, out: &mut Out, why: NoDataApi) {
    let (api, db) = (cx.title(&w.src.id), cx.title(&w.dst.id));
    let text = match (why, cx.en) {
        (NoDataApi::NotAurora, false) => format!(
            "「{api}」から「{db}」への線は、コードに出していません。AppSync がデータベースをデータソースにできるのは、Aurora の Data API を通すときだけのためです。「{db}」のエンジンを Aurora にするか、あいだに関数を置いてください（「{api}」→ 関数 →「{db}」）。"
        ),
        (NoDataApi::NotAurora, true) => format!(
            "The line from \"{api}\" to \"{db}\" is not in the code. AppSync can use a database as a data source only through the Data API of Aurora. Change the engine of \"{db}\" to Aurora, or put a function between them (\"{api}\" → function → \"{db}\")."
        ),
        (NoDataApi::Burstable, false) => format!(
            "「{api}」から「{db}」への線は、コードに出していません。AppSync が使う Data API は、T 系のサイズ（db.t3、db.t4g など）では使えないためです。「{db}」のサイズを、メモリ重視の系列（db.r6g.large など）にするか、あいだに関数を置いてください（「{api}」→ 関数 →「{db}」）。"
        ),
        (NoDataApi::Burstable, true) => format!(
            "The line from \"{api}\" to \"{db}\" is not in the code. The Data API that AppSync uses is not available on T instance classes (db.t3, db.t4g and so on). Change the size of \"{db}\" to a memory-optimized class (such as db.r6g.large), or put a function between them (\"{api}\" → function → \"{db}\")."
        ),
    };
    out.notice("pending", text, vec![w.edge.id.clone()]);
}

/// データソース用のロールの論理 ID。`w.policy` のポリシーが付く先と同じ。
fn role(lid: &str) -> String {
    role_id("appsync", lid)
}
