//! EC2（サーバー）。インスタンスと、処理の部品としての線。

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

/// サーバー 1 つだけの図。`parent` は置く場所、`props` は項目の値。
fn single(parent: Option<&str>, props: Value) -> Graph {
    let mut node = json!({"id": "ec2-1", "kind": "ec2", "title": "管理", "props": props});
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

fn count(out: &Output, typ: &str) -> usize {
    out.blocks.iter().filter(|b| b.typ == typ).count()
}

/// 部品・線 `id` についての、種類 `kind` のお知らせ。
fn notices<'a>(out: &'a Output, kind: &str, id: &str) -> Vec<&'a str> {
    let all = out.notices.iter().filter(|n| n.kind == kind);
    all.filter(|n| n.ids.iter().any(|i| i == id))
        .map(|n| n.text.as_str())
        .collect()
}

/// 既存の相手（論理 ID、タグの名前、許可するアクションの 1 つ）。`ec2_wired` の線の順。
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
fn 置いただけで_インスタンスと_ロール_プロファイル_グループが出る() {
    let out = run(&load("ec2_only"));
    let instance = block(&out, "Instance1");
    assert!(instance.contains("Type: AWS::EC2::Instance"));
    assert!(instance.contains("InstanceType: t4g.micro"));
    assert!(instance.contains("ImageId: !Ref Instance1Image"));
    assert!(instance.contains("IamInstanceProfile: !Ref Instance1InstanceProfile"));
    assert!(instance.contains("SubnetId: !Ref Subnet2"));
    assert!(instance.contains("- !GetAtt Instance1SecurityGroup.GroupId"));
    // メタデータは、トークンを使う読み方だけ。線がなければ、タグは出ない
    assert!(instance.contains("HttpTokens: required"));
    assert!(!instance.contains("Tags") && !instance.contains("InstanceMetadataTags"));
    // 公開の IP アドレスは付けない
    assert!(!instance.contains("NetworkInterfaces") && !instance.contains("DependsOn"));

    let role = block(&out, "Instance1Role");
    assert!(role.contains("Service: ec2.amazonaws.com"));
    assert!(block(&out, "Instance1InstanceProfile").contains("- !Ref Instance1Role"));
    assert!(block(&out, "Instance1SecurityGroup").contains("VpcId: !Ref Vpc1"));
    assert_eq!(count(&out, "AWS::EC2::Instance"), 1);
    assert!(out.permissions.is_empty());
    assert!(notices(&out, "pending", "ec2-1").is_empty());
}

#[test]
fn os_は_最新の_amazon_linux_を_ssm_パラメータから引く() {
    let cases = [
        ("t4g.micro", "arm64"),
        ("m7g.large", "arm64"),
        ("t3.micro", "x86_64"),
        ("c6i.large", "x86_64"),
        ("  ", "arm64"),
    ];
    for (class, cpu) in cases {
        let out = run(&single(Some("subnet-2"), json!({"class": class})));
        let param = format!(
            "  Instance1Image:\n    Type: \"AWS::SSM::Parameter::Value<AWS::EC2::Image::Id>\"\n    Default: \"/aws/service/ami-amazon-linux-latest/al2023-ami-kernel-default-{cpu}\""
        );
        assert!(out.code.contains(&param), "{class}");
        let adjusted = notices(&out, "adjusted", "ec2-1");
        let word = format!("Amazon Linux 2023（{cpu}）");
        assert!(
            adjusted
                .iter()
                .any(|t| t.contains(&word) && t.contains("Instance1Image"))
        );
    }
    // 空のサイズは、初期値にする
    let out = run(&single(Some("subnet-2"), json!({"class": "  "})));
    assert!(block(&out, "Instance1").contains("InstanceType: t4g.micro"));
}

#[test]
fn ssh_の鍵と_22_番の入口は作らず_session_manager_で入れるようにする() {
    let out = run(&load("ec2_wired"));
    assert!(!out.code.contains("KeyName"));
    assert!(!out.code.contains("Port: 22"));
    assert!(
        out.blocks
            .iter()
            .all(|b| b.typ != "AWS::EC2::SecurityGroupIngress")
    );
    assert!(block(&out, "Instance1Role").contains("policy/AmazonSSMManagedInstanceCore"));
    let adjusted = notices(&out, "adjusted", "ec2-1");
    assert!(
        adjusted
            .iter()
            .any(|t| t.contains("SSH の鍵") && t.contains("Session Manager"))
    );
}

#[test]
fn パブリックのサブネットでは_公開の_ip_アドレスを付けて_お知らせに出す() {
    let out = run(&single(Some("subnet-1"), json!({})));
    let instance = block(&out, "Instance1");
    assert!(instance.contains("AssociatePublicIpAddress: true"));
    assert!(instance.contains("SubnetId: !Ref Subnet1"));
    assert!(instance.contains("GroupSet:\n            - !GetAtt Instance1SecurityGroup.GroupId"));
    // サブネットとグループは、ネットワークの口の側にだけ書く
    assert!(!instance.contains("SecurityGroupIds"));
    assert!(instance.contains("DependsOn:\n      - Vpc1GatewayAttachment"));
    let adjusted = notices(&out, "adjusted", "ec2-1");
    assert!(
        adjusted
            .iter()
            .any(|t| t.contains("公開の IP アドレスを付けました"))
    );
}

#[test]
fn 台数が_2_以上なら_同じ設定のインスタンスを台数ぶん出す() {
    let out = run(&single(Some("subnet-2"), json!({"count": "3"})));
    assert_eq!(count(&out, "AWS::EC2::Instance"), 3);
    for id in ["Instance1", "Instance1Instance2", "Instance1Instance3"] {
        let instance = block(&out, id);
        assert!(
            instance.contains("IamInstanceProfile: !Ref Instance1InstanceProfile"),
            "{id}"
        );
        assert!(instance.contains("SubnetId: !Ref Subnet2"), "{id}");
    }
    // ロールとグループは 1 つを共有する
    assert_eq!(count(&out, "AWS::IAM::Role"), 1);
    assert_eq!(count(&out, "AWS::EC2::SecurityGroup"), 1);
    let adjusted = notices(&out, "adjusted", "ec2-1");
    assert!(
        adjusted
            .iter()
            .any(|t| t.contains("同じ設定のサーバー 3 台") && t.contains("Auto Scaling"))
    );

    // 1 台のときは、台数のお知らせを出さない
    let out = run(&single(Some("subnet-2"), json!({"count": "1"})));
    let adjusted = notices(&out, "adjusted", "ec2-1");
    assert!(adjusted.iter().all(|t| !t.contains("Auto Scaling")));
}

#[test]
fn 台数が多すぎるときは_10_台までにして知らせる() {
    let out = run(&single(Some("subnet-2"), json!({"count": "99"})));
    assert_eq!(count(&out, "AWS::EC2::Instance"), 10);
    assert!(has(&out, "Instance1Instance10") && !has(&out, "Instance1Instance11"));
    let adjusted = notices(&out, "adjusted", "ec2-1");
    assert!(
        adjusted
            .iter()
            .any(|t| t.contains("99 台ではなく") && t.contains("10 台"))
    );
    // 0 や読めない値は、1 台
    for count_text in ["0", "abc"] {
        let out = run(&single(Some("subnet-2"), json!({"count": count_text})));
        assert_eq!(count(&out, "AWS::EC2::Instance"), 1, "{count_text}");
    }
}

#[test]
fn 既存の相手への線は_インスタンスのロールにポリシーが付き_場所はタグになる() {
    let out = run(&load("ec2_wired"));
    let instance = block(&out, "Instance1");
    // タグを、サーバーの中から読めるようにする
    assert!(instance.contains("InstanceMetadataTags: enabled"));
    for (i, (target, key, action)) in TARGETS.iter().enumerate() {
        let policy = block(&out, &format!("Instance1To{target}Policy"));
        assert!(
            policy.contains("Roles:\n        - !Ref Instance1Role"),
            "{target}"
        );
        assert!(policy.contains(action), "{target}：{action}");
        let value = if *target == "Model1" {
            "amazon.nova-lite-v1:0".to_string()
        } else {
            format!("!Ref {target}")
        };
        let tag = format!("- Key: {key}\n          Value: {value}");
        assert!(instance.contains(&tag), "{key}");
        let edge = format!("e{}", i + 1);
        let p = out.permissions.iter().find(|p| p.edge == edge).unwrap();
        assert_eq!(p.who, "ec2-1", "{target}");
        assert!(out.marks.iter().any(|m| m.owner == edge), "{edge}");
    }
    // 環境変数の入れ物がないことと、読み方を知らせる。関係する線も入れる
    let told = out
        .notices
        .iter()
        .find(|n| n.text.contains("インスタンスのタグ"));
    let told = told.expect("タグのお知らせがない");
    assert_eq!(told.kind, "adjusted");
    assert!(
        told.text.contains("TABLE_NAME") && told.text.contains("latest/meta-data/tags/instance/")
    );
    assert!(told.ids.iter().any(|i| i == "ec2-1") && told.ids.iter().any(|i| i == "e12"));
    // NAT ゲートウェイがあるので、外の相手に届く
    assert!(notices(&out, "pending", "ec2-1").is_empty());
}

#[test]
fn 台数が_2_以上でも_どのインスタンスにも同じタグが付く() {
    let nodes = json!([
        {"id": "ec2-1", "kind": "ec2", "parent": "subnet-2", "props": {"count": "2"}},
        {"id": "sqs-1", "kind": "sqs"}
    ]);
    let edges = json!([{"id": "e1", "source": "ec2-1", "target": "sqs-1"}]);
    let out = run(&draw("ja", true, nodes, edges));
    for id in ["Instance1", "Instance1Instance2"] {
        assert!(
            block(&out, id).contains("- Key: QUEUE_URL\n          Value: !Ref Queue1"),
            "{id}"
        );
    }
    // ポリシーは 1 つ（ロールを共有している）
    assert_eq!(count(&out, "AWS::IAM::Policy"), 1);
}

#[test]
fn サブネットの外では_コードに出さずに_線ごと知らせる() {
    let nodes = json!([
        {"id": "ec2-1", "kind": "ec2", "title": "管理"},
        {"id": "s3-1", "kind": "s3"}
    ]);
    let edges = json!([{"id": "e1", "source": "ec2-1", "target": "s3-1"}]);
    let out = run(&draw("ja", true, nodes, edges));
    assert!(!out.code.contains("Instance1"));
    assert!(out.permissions.is_empty());
    for id in ["ec2-1", "e1"] {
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
fn 出口のないサブネットから外の相手への線は_届かないことを知らせる() {
    let nodes = json!([
        {"id": "ec2-1", "kind": "ec2", "title": "管理", "parent": "subnet-2"},
        {"id": "s3-1", "kind": "s3", "title": "保管"}
    ]);
    let edges = json!([{"id": "e1", "source": "ec2-1", "target": "s3-1"}]);
    let out = run(&draw("ja", false, nodes.clone(), edges.clone()));
    assert!(has(&out, "Instance1ToBucket1Policy"));
    let pending = notices(&out, "pending", "e1");
    assert!(pending.len() == 1 && pending[0].contains("「管理」から「保管」には届きません"));
    // 線がなければ、サーバーそのものは出口がなくても動く
    let out = run(&draw("ja", false, json!([nodes[0]]), json!([])));
    assert!(notices(&out, "pending", "ec2-1").is_empty());
    // パブリックのサブネットなら、公開の IP アドレスで外へ出られる
    let mut nodes = nodes;
    nodes[0]["parent"] = json!("subnet-1");
    let out = run(&draw("ja", false, nodes, edges));
    assert!(notices(&out, "pending", "e1").is_empty());
}

#[test]
fn 英語のときは_お知らせとコメントも英語になる() {
    let mut g = load("ec2_wired");
    g.lang = "en".into();
    let out = run(&g);
    assert!(out.code.contains("# Role for 管理"));
    assert!(
        out.code
            .contains("# Instance profile that gives the role to 管理")
    );
    for n in out
        .notices
        .iter()
        .filter(|n| n.ids.iter().any(|i| i == "ec2-1"))
    {
        assert!(!n.text.contains('。'), "{}", n.text);
    }
    let told = out
        .notices
        .iter()
        .any(|n| n.text.contains("as instance tags"));
    assert!(told);
}
