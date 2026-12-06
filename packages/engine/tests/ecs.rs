//! ECS（コンテナ）。Fargate のサービスと、処理の部品としての線、Step Functions からの起動。

use engine::model::{Graph, Output};
use engine::{build, generate};
use serde_json::{Value, json};

fn load(name: &str) -> Graph {
    let path = format!("{}/tests/graphs/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// 変換して、参照・待ちあい・重複がないことも確かめる。
fn run(g: &Graph) -> Output {
    let built = build::build(g);
    assert_eq!(build::dangling(&built), Vec::<String>::new());
    assert_eq!(build::cycle(&built.resources), None);
    assert_eq!(build::duplicates(&built), Vec::<String>::new());
    generate(g)
}

/// VPC（パブリックの `subnet-1`、プライベートの `subnet-2`）に、部品と線を足した図。
/// `nat` なら、NAT ゲートウェイも置く。
fn draw(lang: &str, nat: bool, nodes: Value, edges: Value) -> Graph {
    let mut all = vec![
        json!({"id": "vpc-1", "kind": "vpc", "title": "VPC"}),
        json!({"id": "subnet-1", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.0.0/24", "scope": "パブリック"}}),
        json!({"id": "subnet-2", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.1.0/24"}}),
    ];
    if nat {
        all.push(json!({"id": "natgw-1", "kind": "natgw", "parent": "subnet-1"}));
    }
    all.extend(nodes.as_array().unwrap().iter().cloned());
    serde_json::from_value(json!({"lang": lang, "nodes": all, "edges": edges})).unwrap()
}

/// コンテナ 1 つだけの図。`parent` は置く場所、`props` は項目の値。
fn single(parent: Option<&str>, props: Value) -> Graph {
    let mut node = json!({"id": "ecs-1", "kind": "ecs", "title": "受付", "props": props});
    if let Some(parent) = parent {
        node["parent"] = json!(parent);
    }
    draw("ja", true, json!([node]), json!([]))
}

/// 論理 ID `id` のリソースの行。
fn block(out: &Output, id: &str) -> String {
    let b = out.blocks.iter().find(|b| b.id == id);
    let b = b.unwrap_or_else(|| panic!("{id} がない"));
    let lines: Vec<&str> = out.code.lines().collect();
    lines[b.start..b.end].join("\n")
}

fn has(out: &Output, id: &str) -> bool {
    out.blocks.iter().any(|b| b.id == id)
}

/// 部品・線 `id` についての、種類 `kind` のお知らせ。
fn notices<'a>(out: &'a Output, kind: &str, id: &str) -> Vec<&'a str> {
    let all = out.notices.iter().filter(|n| n.kind == kind);
    all.filter(|n| n.ids.iter().any(|i| i == id))
        .map(|n| n.text.as_str())
        .collect()
}

/// 既存の相手（論理 ID、環境変数の名前、許可するアクションの 1 つ）。`ecs_wired`・`ec2_wired` の線の順。
const TARGETS: [(&str, &str, &str); 12] = [
    ("Table1", "TABLE_NAME", "dynamodb:GetItem"),
    ("Bucket1", "BUCKET_NAME", "s3:GetObject"),
    ("Queue1", "QUEUE_URL", "sqs:SendMessage"),
    ("Topic1", "TOPIC_ARN", "sns:Publish"),
    ("Bus1", "EVENT_BUS_NAME", "events:PutEvents"),
    ("Stream1", "STREAM_NAME", "kinesis:PutRecord"),
    (
        "DeliveryStream1",
        "DELIVERY_STREAM_NAME",
        "firehose:PutRecord",
    ),
    ("Identity1", "SES_IDENTITY", "ses:SendEmail"),
    (
        "StateMachine1",
        "STATE_MACHINE_ARN",
        "states:StartExecution",
    ),
    ("Secret1", "SECRET_ARN", "secretsmanager:GetSecretValue"),
    ("Model1", "BEDROCK_MODEL_ID", "bedrock:InvokeModel"),
    ("Function1", "FUNCTION_NAME", "lambda:InvokeFunction"),
];

#[test]
fn 置いただけで_サービスと_クラスター_タスク定義_ログ_2_つのロールが出る() {
    let out = run(&load("ecs_only"));
    let service = block(&out, "EcsService1");
    assert!(service.contains("Type: AWS::ECS::Service"));
    assert!(service.contains("Cluster: !Ref EcsService1Cluster"));
    assert!(service.contains("TaskDefinition: !Ref EcsService1TaskDefinition"));
    assert!(service.contains("LaunchType: FARGATE"));
    assert!(service.contains("DesiredCount: 1"));
    // 起動に失敗しつづけるときに、作成が止まったままにならない
    assert!(service.contains("DeploymentCircuitBreaker:\n          Enable: true"));
    assert!(service.contains("- !GetAtt EcsService1SecurityGroup.GroupId"));
    // 線がなければ、ロードバランサーの欄は出ない
    assert!(!service.contains("LoadBalancers"));

    let task = block(&out, "EcsService1TaskDefinition");
    assert!(task.contains("NetworkMode: awsvpc"));
    assert!(task.contains("Cpu: \"256\"") && task.contains("Memory: \"512\""));
    assert!(task.contains("ExecutionRoleArn: !GetAtt EcsService1ExecutionRole.Arn"));
    assert!(task.contains("TaskRoleArn: !GetAtt EcsService1TaskRole.Arn"));
    assert!(task.contains("Image: !Ref EcsService1Image"));
    assert!(task.contains("ContainerPort: 8080"));
    assert!(task.contains("awslogs-group: !Ref EcsService1LogGroup"));
    assert!(!task.contains("Environment"));
    assert!(
        out.code
            .contains("Parameters:\n  EcsService1Image:\n    Type: String")
    );

    // タスクロールは、ほかのアカウントのタスクに使われないように絞る。実行ロールは、イメージとログの権限だけ
    let role = block(&out, "EcsService1TaskRole");
    assert!(role.contains("Service: ecs-tasks.amazonaws.com"));
    assert!(role.contains("\"aws:SourceAccount\": !Ref AWS::AccountId"));
    assert!(!role.contains("ManagedPolicyArns"));
    assert!(block(&out, "EcsService1ExecutionRole").contains("AmazonECSTaskExecutionRolePolicy"));
    for id in ["EcsService1Cluster", "EcsService1LogGroup"] {
        assert!(has(&out, id), "{id}");
    }
    assert!(block(&out, "EcsService1SecurityGroup").contains("VpcId: !Ref Vpc1"));
    assert!(out.permissions.is_empty());
}

#[test]
fn イメージをパラメータにしたことを_お知らせに出す() {
    let out = run(&load("ecs_only"));
    let adjusted = notices(&out, "adjusted", "ecs-1");
    assert!(adjusted[0].contains("パラメータ（EcsService1Image）"));
    assert!(adjusted[0].contains("8080 番ポート"));
    assert!(
        adjusted[0].contains("EcsService1Cluster") && adjusted[0].contains("EcsService1LogGroup")
    );
    assert!(notices(&out, "pending", "ecs-1").is_empty());
}

#[test]
fn パブリックのサブネットでは_公開の_ip_アドレスを付けて_お知らせに出す() {
    let out = run(&load("ecs_only"));
    let service = block(&out, "EcsService1");
    assert!(service.contains("- !Ref Subnet1"));
    assert!(service.contains("AssignPublicIp: ENABLED"));
    // 公開の IP アドレスは、ゲートウェイが VPC に付くのを待つ
    assert!(service.contains("DependsOn:\n      - Vpc1GatewayAttachment"));
    let adjusted = notices(&out, "adjusted", "ecs-1");
    assert!(
        adjusted
            .iter()
            .any(|t| t.contains("公開の IP アドレスを付けました"))
    );
    // 内向きは開けない
    assert!(
        out.blocks
            .iter()
            .all(|b| b.typ != "AWS::EC2::SecurityGroupIngress")
    );
}

#[test]
fn プライベートのサブネットでは_公開の_ip_アドレスを付けない() {
    let out = run(&single(Some("subnet-2"), json!({})));
    let service = block(&out, "EcsService1");
    assert!(service.contains("- !Ref Subnet2"));
    assert!(service.contains("AssignPublicIp: DISABLED"));
    assert!(!service.contains("DependsOn"));
    // NAT ゲートウェイがあるので、イメージを取り出せる
    assert!(notices(&out, "pending", "ecs-1").is_empty());
}

#[test]
fn 外への出口がないと_起動できないことを知らせる() {
    for (lang, word) in [
        ("ja", "このままでは起動できません"),
        ("en", "cannot start as it is"),
    ] {
        let node = json!({"id": "ecs-1", "kind": "ecs", "parent": "subnet-2"});
        let out = run(&draw(lang, false, json!([node]), json!([])));
        // コードは出す（NAT ゲートウェイを勝手に足さない）
        assert!(has(&out, "EcsService1") && !has(&out, "Nat1"));
        let pending = notices(&out, "pending", "ecs-1");
        assert!(
            pending.len() == 1 && pending[0].contains(word),
            "{pending:?}"
        );
    }
}

#[test]
fn サブネットの外では_コードに出さずに_線ごと知らせる() {
    let nodes = json!([
        {"id": "ecs-1", "kind": "ecs", "title": "受付"},
        {"id": "dynamodb-1", "kind": "dynamodb"},
        {"id": "stepfunctions-1", "kind": "stepfunctions"}
    ]);
    let edges = json!([
        {"id": "e1", "source": "ecs-1", "target": "dynamodb-1"},
        {"id": "e2", "source": "stepfunctions-1", "target": "ecs-1"}
    ]);
    let out = run(&draw("ja", true, nodes, edges));
    assert!(out.blocks.iter().all(|b| !b.id.starts_with("EcsService1")));
    assert!(!out.code.contains("EcsService1"));
    assert!(out.permissions.is_empty());
    for id in ["ecs-1", "e1", "e2"] {
        let pending = notices(&out, "pending", id);
        assert!(
            pending
                .iter()
                .any(|t| t.contains("サブネットの箱に置くと出ます")),
            "{id}"
        );
    }
}

#[test]
fn cpu_とメモリを_fargate_が受けつける組み合わせに合わせる() {
    let cases = [
        ("0.25 vCPU", "512", "256", "512", false),
        ("0.25 vCPU", "600", "256", "1024", true),
        ("0.25 vCPU", "4096", "256", "2048", true),
        ("0.5 vCPU", "100", "512", "1024", true),
        ("1 vCPU", "3000", "1024", "3072", true),
        ("1 vCPU", "8192", "1024", "8192", false),
        ("2 vCPU", "99999", "2048", "16384", true),
        ("8 vCPU", "512", "256", "512", false),
    ];
    for (cpu, memory, want_cpu, want_memory, told) in cases {
        let out = run(&single(
            Some("subnet-2"),
            json!({"cpu": cpu, "memory": memory}),
        ));
        let task = block(&out, "EcsService1TaskDefinition");
        assert!(
            task.contains(&format!("Cpu: \"{want_cpu}\"")),
            "{cpu} {memory}"
        );
        assert!(
            task.contains(&format!("Memory: \"{want_memory}\"")),
            "{cpu} {memory}"
        );
        let adjusted = notices(&out, "adjusted", "ecs-1");
        let word = format!("{memory} MB から {want_memory} MB に合わせました");
        assert_eq!(
            adjusted.iter().any(|t| t.contains(&word)),
            told,
            "{cpu} {memory}"
        );
    }
}

#[test]
fn 台数は_動かしつづけるタスクの数になる() {
    for (count, want) in [("3", 3), ("0", 0), ("-2", 0), ("abc", 1)] {
        let out = run(&single(Some("subnet-2"), json!({"count": count})));
        let line = format!("DesiredCount: {want}\n");
        assert!(block(&out, "EcsService1").contains(&line), "{count}");
    }
}

#[test]
fn 既存の相手への線は_タスクロールにポリシーが付き_コンテナの環境変数になる() {
    let out = run(&load("ecs_wired"));
    let task = block(&out, "EcsService1TaskDefinition");
    for (i, (target, env, action)) in TARGETS.iter().enumerate() {
        let policy = block(&out, &format!("EcsService1To{target}Policy"));
        assert!(
            policy.contains("Roles:\n        - !Ref EcsService1TaskRole"),
            "{target}"
        );
        assert!(policy.contains(action), "{target}：{action}");
        let value = if *target == "Model1" {
            "amazon.nova-lite-v1:0".to_string()
        } else {
            format!("!Ref {target}")
        };
        let var = format!("- Name: {env}\n              Value: {value}");
        assert!(task.contains(&var), "{env}");
        // 権限の記録は、コンテナのものになる
        let edge = format!("e{}", i + 1);
        let p = out.permissions.iter().find(|p| p.edge == edge).unwrap();
        assert_eq!(p.who, "ecs-1", "{target}");
        // 環境変数の行は、もとの線と対応づく
        assert!(out.marks.iter().any(|m| m.owner == edge), "{edge}");
    }
    // 実行ロールには、線の権限を付けない
    assert!(!out.code.contains("- !Ref EcsService1ExecutionRole"));
    // NAT ゲートウェイがあるので、外の相手に届く
    assert!(notices(&out, "pending", "ecs-1").is_empty());
}

#[test]
fn 同じ種類の相手が複数あると_環境変数の名前に相手の_id_が付く() {
    let nodes = json!([
        {"id": "ecs-1", "kind": "ecs", "parent": "subnet-2"},
        {"id": "dynamodb-1", "kind": "dynamodb"},
        {"id": "dynamodb-2", "kind": "dynamodb"}
    ]);
    let edges = json!([
        {"id": "e1", "source": "ecs-1", "target": "dynamodb-1", "access": "read"},
        {"id": "e2", "source": "ecs-1", "target": "dynamodb-2", "access": "write"}
    ]);
    let out = run(&draw("ja", true, nodes, edges));
    let task = block(&out, "EcsService1TaskDefinition");
    assert!(task.contains("- Name: TABLE_NAME_TABLE1\n              Value: !Ref Table1"));
    assert!(task.contains("- Name: TABLE_NAME_TABLE2\n              Value: !Ref Table2"));
    // 読むだけの線には、書くアクションを付けない
    let read = block(&out, "EcsService1ToTable1Policy");
    assert!(read.contains("dynamodb:GetItem") && !read.contains("dynamodb:PutItem"));
    let write = block(&out, "EcsService1ToTable2Policy");
    assert!(write.contains("dynamodb:PutItem") && !write.contains("dynamodb:GetItem"));
}

#[test]
fn 出口のないサブネットから外の相手への線は_届かないことを知らせる() {
    let nodes = json!([
        {"id": "ecs-1", "kind": "ecs", "title": "受付", "parent": "subnet-2"},
        {"id": "dynamodb-1", "kind": "dynamodb", "title": "orders"}
    ]);
    let edges = json!([{"id": "e1", "source": "ecs-1", "target": "dynamodb-1"}]);
    let out = run(&draw("ja", false, nodes.clone(), edges.clone()));
    // 線のコードは出したまま
    assert!(has(&out, "EcsService1ToTable1Policy"));
    let pending = notices(&out, "pending", "e1");
    assert!(pending.len() == 1 && pending[0].contains("「受付」から「orders」には届きません"));
    // パブリックのサブネットなら、公開の IP アドレスで外へ出られる
    let mut nodes = nodes;
    nodes[0]["parent"] = json!("subnet-1");
    let out = run(&draw("ja", false, nodes, edges));
    assert!(notices(&out, "pending", "e1").is_empty());
    assert!(notices(&out, "pending", "ecs-1").is_empty());
}

#[test]
fn ワークフローからの線は_タスクを起動して_終わるのを待つステップになる() {
    let out = run(&load("ecs_wired"));
    let machine = block(&out, "StateMachine2");
    assert!(machine.contains("Resource: !Sub \"arn:${AWS::Partition}:states:::ecs:runTask.sync\""));
    assert!(machine.contains("LaunchType: FARGATE"));
    assert!(machine.contains("Cluster: !GetAtt EcsService1Cluster.Arn"));
    assert!(machine.contains("TaskDefinition: !Ref EcsService1TaskDefinition"));
    // サービスと同じサブネット・グループで動かす
    assert!(machine.contains("- !Ref Subnet2"));
    assert!(machine.contains("- !GetAtt EcsService1SecurityGroup.GroupId"));
    assert!(machine.contains("AssignPublicIp: DISABLED"));
    assert!(machine.contains(
        "- Name: INPUT\n                        \"Value.$\": \"States.JsonToString($)\""
    ));
    // 権限が付いてから動きだす
    assert!(machine.contains("DependsOn:\n      - StateMachine2ToEcsService1Policy"));

    let policy = block(&out, "StateMachine2ToEcsService1Policy");
    assert!(policy.contains("Roles:\n        - !Ref StateMachine2Role"));
    assert!(
        policy
            .contains("Action: ecs:RunTask\n            Resource: !Ref EcsService1TaskDefinition")
    );
    // ロールを渡せるのは、この 2 つを、ECS のタスクにだけ
    assert!(policy.contains(
        "- !GetAtt EcsService1ExecutionRole.Arn\n              - !GetAtt EcsService1TaskRole.Arn"
    ));
    assert!(policy.contains("\"iam:PassedToService\": ecs-tasks.amazonaws.com"));
    // 待つための権限は、このクラスターのタスクと、Step Functions が管理するルールだけ
    assert!(policy.contains(":task/${EcsService1Cluster}/*"));
    assert!(policy.contains(":rule/StepFunctionsGetEventsForECSTaskRule"));
    assert!(!policy.contains("Resource: \"*\""));

    let p = out.permissions.iter().find(|p| p.edge == "e21").unwrap();
    assert_eq!(
        (p.who.as_str(), p.what.as_str()),
        ("stepfunctions-2", "ecs-1")
    );
    assert_eq!(p.verbs, ["invoke"]);
    assert!(p.actions.iter().any(|a| a == "ecs:RunTask"));
    let adjusted = notices(&out, "adjusted", "e21");
    assert!(
        adjusted
            .iter()
            .any(|t| t.contains("終わるのを待ちます") && t.contains("台数を 0"))
    );
}

#[test]
fn 高速のワークフローは_タスクの終わりを待たない() {
    let out = run(&load("ecs_wired"));
    let machine = block(&out, "StateMachine3");
    assert!(machine.contains("states:::ecs:runTask\""));
    let policy = block(&out, "StateMachine3ToEcsService1Policy");
    assert!(policy.contains("ecs:RunTask") && policy.contains("iam:PassRole"));
    assert!(!policy.contains("ecs:StopTask") && !policy.contains("events:PutRule"));
    let adjusted = notices(&out, "adjusted", "e22");
    assert!(adjusted.iter().any(|t| t.contains("待たずに次へ進みます")));
}

#[test]
fn ワークフローと呼びあうときは_待ちあう環境変数を外す() {
    let nodes = json!([
        {"id": "ecs-1", "kind": "ecs", "title": "受付", "parent": "subnet-2"},
        {"id": "stepfunctions-1", "kind": "stepfunctions", "title": "手順"}
    ]);
    let edges = json!([
        {"id": "e1", "source": "ecs-1", "target": "stepfunctions-1"},
        {"id": "e2", "source": "stepfunctions-1", "target": "ecs-1"}
    ]);
    let out = run(&draw("ja", true, nodes, edges));
    // ステートマシンがタスク定義を指すので、タスク定義からは指せない。権限は、どちらも付く
    assert!(!block(&out, "EcsService1TaskDefinition").contains("STATE_MACHINE_ARN"));
    assert!(has(&out, "EcsService1ToStateMachine1Policy"));
    assert!(has(&out, "StateMachine1ToEcsService1Policy"));
    let adjusted = notices(&out, "adjusted", "e1");
    assert!(adjusted.iter().any(|t| t.contains("STATE_MACHINE_ARN")));
}

#[test]
fn 英語のときは_お知らせとコメントも英語になる() {
    let mut g = load("ecs_wired");
    g.lang = "en".into();
    let out = run(&g);
    assert!(out.code.contains("# Task role for 受付"));
    assert!(
        out.code
            .contains("# Execution role (image pull and logs) for 受付")
    );
    for n in out
        .notices
        .iter()
        .filter(|n| n.ids.iter().any(|i| i == "ecs-1" || i == "e21"))
    {
        assert!(!n.text.contains('。'), "{}", n.text);
    }
}
