//! Step Functions（ワークフロー）。ステートマシンと、その実行ロールを出す。
//!
//! 定義は、出ていく線から作る。線の順に、つないだ相手を 1 つずつ呼ぶ（前のステップの出力が、次の入力になる）。
//! 相手がなければ、何もしないステップ 1 つにする（ステップが 0 個の定義は作れないため）。
//!
//! 自分に伝えること：`step`（相手を呼ぶステップ。値はステートの中身、`depends_on` は先に要るポリシー）。

use super::{Part, bedrock, dynamodb, ecs};
use crate::ir::{Group, Resource, Val, att, list, map, owned, r, s, sub};
use crate::model::Node;
use crate::wire::{Ctx, Out, Wire, document, statement};

pub struct Def;

/// 種類が「高速」か。
fn express(n: &Node) -> bool {
    n.text("type") == Some("高速")
}

/// サービスを呼ぶステップ。`service` は `lambda:invoke` など。
fn task(service: &str, parameters: Vec<(&str, Val)>) -> Vec<(&'static str, Val)> {
    vec![
        ("Type", s("Task")),
        (
            "Resource",
            sub(&format!("arn:${{AWS::Partition}}:states:::{service}")),
        ),
        ("Parameters", map(parameters)),
    ]
}

/// いまの入力を、文字列にしたもの。
const INPUT_TEXT: &str = "States.JsonToString($)";
/// 実行ごとに違う名前。
const EXECUTION: &str = "$$.Execution.Name";

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("StateMachine")
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let title = cx.title(&n.id);
        let role = cx.role_of(n);
        let steps = cx.facts(n, "step");

        let mut depends_on = Vec::new();
        let mut states = Vec::new();
        for (i, f) in steps.iter().enumerate() {
            depends_on.extend(f.depends_on.iter().cloned());
            let Val::Map(mut state) = f.value.clone() else {
                continue;
            };
            let link = match steps.get(i + 1) {
                Some(next) => ("Next".to_string(), s(&next.other)),
                None => ("End".to_string(), Val::Bool(true)),
            };
            state.push(link);
            states.push((f.other.clone(), owned(&f.edge, Val::Map(state))));
        }
        let start = match steps.first() {
            Some(first) => first.other.clone(),
            None => {
                let pass = map(vec![("Type", s("Pass")), ("End", Val::Bool(true))]);
                states.push(("Start".to_string(), pass));
                "Start".to_string()
            }
        };
        let names: Vec<String> = steps
            .iter()
            .map(|f| {
                let name = cx.title(&f.other_node);
                if cx.en {
                    format!("\"{name}\"")
                } else {
                    format!("「{name}」")
                }
            })
            .collect();
        let text = match (cx.en, names.len()) {
            (true, 0) => format!(
                "The definition of \"{title}\" has a single step that does nothing, because nothing is connected from it yet. Connect it to other parts and it will call them in order."
            ),
            (false, 0) => format!(
                "「{title}」の定義は、何もしないステップ 1 つにしました。呼ぶ相手がまだつながっていないためです。相手をつなぐと、順に呼ぶ定義になります。"
            ),
            (true, 1) => format!(
                "The definition of \"{title}\" calls {}. The diagram has no way to draw branches or other steps, so edit the definition for those.",
                names[0]
            ),
            (false, 1) => format!(
                "「{title}」の定義は、{} を呼ぶ形にしました。分岐やほかのステップは図に描けないので、必要なら定義を書きかえてください。",
                names[0]
            ),
            (true, _) => format!(
                "The definition of \"{title}\" calls {} in the order the lines were drawn. The diagram has no way to draw order or branches, so edit the definition for those.",
                names.join(", ")
            ),
            (false, _) => format!(
                "「{title}」の定義は、線をつないだ順に {} を呼ぶ形にしました。順番や分岐は図に描けないので、必要なら定義を書きかえてください。",
                names.join("、")
            ),
        };
        let mut ids = vec![n.id.clone()];
        ids.extend(steps.iter().map(|f| f.edge.clone()));
        out.notice("adjusted", text, ids);

        let kind = if express(n) { "EXPRESS" } else { "STANDARD" };
        let props = map(vec![
            ("StateMachineType", s(kind)),
            ("RoleArn", att(&role, "Arn")),
            (
                "Definition",
                map(vec![("StartAt", s(&start)), ("States", Val::Map(states))]),
            ),
        ]);
        // 権限が付く前に動きだすと失敗するので、ポリシーを待つ
        out.add(
            cx.part(n, "AWS::StepFunctions::StateMachine", props)
                .after(depends_on),
        );

        let comment = if cx.en {
            format!("Execution role for {title}")
        } else {
            format!("{title} の実行ロール")
        };
        // ほかのアカウントのステートマシンに使われないように、アカウントで絞る
        // （ステートマシンの ARN で絞ると、ステートマシンと待ちあいになる）
        let props = map(vec![(
            "AssumeRolePolicyDocument",
            document(vec![map(vec![
                ("Effect", s("Allow")),
                (
                    "Principal",
                    map(vec![("Service", s("states.amazonaws.com"))]),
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
        )]);
        out.add(Resource::new(
            &role,
            "AWS::IAM::Role",
            Group::Permission,
            &n.id,
            &comment,
            props,
        ));
    }

    /// 処理の部品 → ステートマシン：実行を始める権限と、ステートマシンの ARN。
    fn incoming(&self, _cx: &Ctx, w: &Wire, out: &mut Out) {
        let mut actions = vec!["states:StartExecution"];
        if express(w.dst) {
            // 高速は、結果を待つ呼び方もできる
            actions.push("states:StartSyncExecution");
        }
        let st = statement(&actions, r(&w.z));
        w.policy(out, w.src, vec!["invoke"], vec![st]);
        w.env(out, "STATE_MACHINE_ARN", r(&w.z));
    }

    /// ステートマシン → 相手：呼ぶ権限と、定義のステップ。
    fn outgoing(&self, cx: &Ctx, w: &Wire, out: &mut Out) {
        let z = &w.z;
        let (verbs, statements, mut state) = match w.dst.kind.as_str() {
            "lambda" => {
                let mut state = task(
                    "lambda:invoke",
                    vec![("FunctionName", att(z, "Arn")), ("Payload.$", s("$"))],
                );
                // 関数の返り値だけを、次のステップに渡す
                state.push(("OutputPath", s("$.Payload")));
                (
                    vec!["invoke"],
                    vec![statement(&["lambda:InvokeFunction"], att(z, "Arn"))],
                    state,
                )
            }
            "dynamodb" => {
                let key = dynamodb::key_of(w.dst);
                let id = map(vec![("S.$", s(EXECUTION))]);
                let mut statements = Vec::new();
                // 書ける線は「実行の名前をキーにして、入力を 1 件書く」、読むだけの線は「同じキーで 1 件読む」
                let state = if w.write {
                    statements.push(statement(&["dynamodb:PutItem"], att(z, "Arn")));
                    let body = if key == "input" { "data" } else { "input" };
                    let item = map(vec![(key, id), (body, map(vec![("S.$", s(INPUT_TEXT))]))]);
                    task(
                        "dynamodb:putItem",
                        vec![("TableName", r(z)), ("Item", item)],
                    )
                } else {
                    task(
                        "dynamodb:getItem",
                        vec![("TableName", r(z)), ("Key", map(vec![(key, id)]))],
                    )
                };
                if w.read {
                    statements.push(statement(&["dynamodb:GetItem"], att(z, "Arn")));
                }
                (w.verbs(), statements, state)
            }
            "sqs" => {
                let mut p = vec![("QueueUrl", r(z)), ("MessageBody.$", s(INPUT_TEXT))];
                if w.dst.flag("fifo", false) {
                    // FIFO は、グループと、重複を見分ける ID がないと送れない
                    p.push(("MessageGroupId.$", s(EXECUTION)));
                    p.push(("MessageDeduplicationId.$", s("States.UUID()")));
                }
                (
                    vec!["send"],
                    vec![statement(&["sqs:SendMessage"], att(z, "Arn"))],
                    task("sqs:sendMessage", p),
                )
            }
            "sns" => {
                let mut p = vec![("TopicArn", r(z)), ("Message.$", s(INPUT_TEXT))];
                if w.dst.flag("fifo", false) {
                    p.push(("MessageGroupId.$", s(EXECUTION)));
                    p.push(("MessageDeduplicationId.$", s("States.UUID()")));
                }
                (
                    vec!["send"],
                    vec![statement(&["sns:Publish"], r(z))],
                    task("sns:publish", p),
                )
            }
            "eventbridge" => {
                let entry = map(vec![
                    ("EventBusName", r(z)),
                    ("Source", s("app.workflow")),
                    ("DetailType", s(&w.a)),
                    ("Detail.$", s("$")),
                ]);
                (
                    vec!["send"],
                    vec![statement(&["events:PutEvents"], att(z, "Arn"))],
                    task("events:putEvents", vec![("Entries", list(vec![entry]))]),
                )
            }
            "ecs" => {
                // サブネットに置かれていないコンテナへの線は、ここには届かない
                let Some(awsvpc) = ecs::awsvpc(cx, w.dst) else {
                    return;
                };
                let (cluster, definition) = (ecs::cluster_id(z), ecs::task_definition_id(z));
                // 標準は、タスクが終わるまで待つ。高速は待つ呼び方を使えないので、起動だけする
                let wait = !express(w.src);
                let input = map(vec![("Name", s("INPUT")), ("Value.$", s(INPUT_TEXT))]);
                let container = map(vec![
                    ("Name", s(ecs::CONTAINER)),
                    ("Environment", list(vec![input])),
                ]);
                let state = task(
                    if wait {
                        "ecs:runTask.sync"
                    } else {
                        "ecs:runTask"
                    },
                    vec![
                        ("LaunchType", s("FARGATE")),
                        ("Cluster", att(&cluster, "Arn")),
                        ("TaskDefinition", r(&definition)),
                        (
                            "NetworkConfiguration",
                            map(vec![("AwsvpcConfiguration", awsvpc)]),
                        ),
                        (
                            "Overrides",
                            map(vec![("ContainerOverrides", list(vec![container]))]),
                        ),
                    ],
                );
                let roles = list(vec![
                    att(&ecs::execution_role_id(z), "Arn"),
                    att(&cx.role_of(w.dst), "Arn"),
                ]);
                let mut statements = vec![
                    statement(&["ecs:RunTask"], r(&definition)),
                    // タスクにロールを持たせるための権限。ECS のタスクに渡すときだけ
                    map(vec![
                        ("Effect", s("Allow")),
                        ("Action", s("iam:PassRole")),
                        ("Resource", roles),
                        (
                            "Condition",
                            map(vec![(
                                "StringEquals",
                                map(vec![("iam:PassedToService", s("ecs-tasks.amazonaws.com"))]),
                            )]),
                        ),
                    ]),
                ];
                if wait {
                    // 終わるのを待つには、タスクのようすを見る権限と、終了の知らせを受けるルール（Step Functions が管理する）が要る
                    let tasks = format!(
                        "arn:${{AWS::Partition}}:ecs:${{AWS::Region}}:${{AWS::AccountId}}:task/${{{cluster}}}/*"
                    );
                    statements.push(statement(
                        &["ecs:StopTask", "ecs:DescribeTasks"],
                        sub(&tasks),
                    ));
                    statements.push(statement(
                        &["events:PutTargets", "events:PutRule", "events:DescribeRule"],
                        sub(
                            "arn:${AWS::Partition}:events:${AWS::Region}:${AWS::AccountId}:rule/StepFunctionsGetEventsForECSTaskRule",
                        ),
                    ));
                }
                let (from, to) = (cx.title(&w.src.id), cx.title(&w.dst.id));
                out.notice(
                    "adjusted",
                    match (cx.en, wait) {
                        (true, true) => format!(
                            "\"{from}\" starts one more task of \"{to}\" and waits for it to end, apart from the tasks its service keeps running. The input is passed in the environment variable INPUT. If \"{to}\" should run only when called, set its count to 0."
                        ),
                        (false, true) => format!(
                            "「{from}」は、「{to}」のサービスが動かしつづけるタスクとは別に、タスクを 1 つ起動して、終わるのを待ちます。入力は、環境変数 INPUT で渡します。呼ばれたときだけ動かしたいなら、「{to}」の台数を 0 にしてください。"
                        ),
                        (true, false) => format!(
                            "\"{from}\" starts one more task of \"{to}\" and goes on without waiting for it to end, apart from the tasks its service keeps running. An express workflow cannot wait for a task. The input is passed in the environment variable INPUT. If \"{to}\" should run only when called, set its count to 0."
                        ),
                        (false, false) => format!(
                            "「{from}」は、「{to}」のサービスが動かしつづけるタスクとは別に、タスクを 1 つ起動して、終わるのを待たずに次へ進みます。高速のワークフローは、タスクの終わりを待てないためです。入力は、環境変数 INPUT で渡します。呼ばれたときだけ動かしたいなら、「{to}」の台数を 0 にしてください。"
                        ),
                    },
                    vec![w.edge.id.clone()],
                );
                (vec!["invoke"], statements, state)
            }
            "bedrock" => {
                // モデルが決まっていない線は、ここには届かない
                let Some(model) = bedrock::model_of(w.dst) else {
                    return;
                };
                // 入力の形がモデルごとに違う InvokeModel ではなく、どのモデルにも同じ形で送れる Converse を使う
                let message = map(vec![
                    ("Role", s("user")),
                    ("Content", list(vec![map(vec![("Text.$", s(INPUT_TEXT))])])),
                ]);
                (
                    vec!["invoke"],
                    vec![statement(&["bedrock:InvokeModel"], model.resource)],
                    task(
                        "aws-sdk:bedrockruntime:converse",
                        vec![("ModelId", s(&model.id)), ("Messages", list(vec![message]))],
                    ),
                )
            }
            _ => return,
        };
        state.insert(0, ("Comment", s(&w.comment)));
        let policy = w.policy(out, w.src, verbs, statements);
        w.tell(out, w.src, "step", map(state), vec![policy]);
    }
}
