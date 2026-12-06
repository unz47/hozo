//! RDS（データベース）と、処理の部品からの線。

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

/// プライベートのサブネットが `subnets` 個の VPC に、項目 `props` のデータベースを 1 つ置いた図。
fn one(subnets: usize, props: Value) -> Graph {
    let mut nodes = vec![json!({"id": "vpc-1", "kind": "vpc", "title": "本番"})];
    for i in 1..=subnets {
        nodes.push(
            json!({"id": format!("subnet-{i}"), "kind": "subnet", "parent": "vpc-1",
            "props": {"cidr": format!("10.0.{i}.0/24")}}),
        );
    }
    nodes.push(
        json!({"id": "rds-1", "kind": "rds", "title": "DB", "parent": "subnet-1", "props": props}),
    );
    serde_json::from_value(json!({"nodes": nodes, "edges": []})).unwrap()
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

#[test]
fn postgresql_は_インスタンスと_サブネットグループと_セキュリティグループになる() {
    let out = run(&load("rds_alone"));
    let db = block(&out, "Database1");
    assert!(db.contains("Type: AWS::RDS::DBInstance"));
    for line in [
        "Engine: postgres",
        "DBInstanceClass: db.t4g.micro",
        "AllocatedStorage: \"20\"",
        "StorageEncrypted: true",
        "DBSubnetGroupName: !Ref Database1SubnetGroup",
        "- !GetAtt Database1SecurityGroup.GroupId",
        "Port: \"5432\"",
        "MultiAZ: false",
        // 置かれたサブネット（1 つめ）のゾーンに作る
        "AvailabilityZone: !Select [0, !GetAZs \"\"]",
    ] {
        assert!(db.contains(line), "{line}");
    }
    // サブネットグループは、2 つのゾーンのサブネット。先頭は置かれたサブネット
    let group = block(&out, "Database1SubnetGroup");
    assert!(group.contains("Type: AWS::RDS::DBSubnetGroup"));
    assert!(group.contains("        - !Ref Subnet1\n        - !Ref Subnet2"));
    assert!(block(&out, "Database1SecurityGroup").contains("VpcId: !Ref Vpc1"));
}

#[test]
fn パスワードはテンプレートに書かず_rds_に管理させる() {
    let out = run(&load("rds_alone"));
    assert_eq!(
        out.code.matches("ManageMasterUserPassword: true").count(),
        4
    );
    assert!(!out.code.contains(" MasterUserPassword:"));
    assert!(!out.code.contains("Parameters:"));
    // ユーザー名は、エンジンごとの定番（PostgreSQL では admin を使えない）
    assert!(block(&out, "Database1").contains("MasterUsername: postgres"));
    assert!(block(&out, "Database2").contains("MasterUsername: admin"));
    assert!(block(&out, "Database3").contains("MasterUsername: postgres"));
    assert!(block(&out, "Database4").contains("MasterUsername: admin"));
    let n = notices(&out, "adjusted", "rds-1");
    assert_eq!(n.len(), 1, "{n:?}");
    for word in [
        "サブネットグループ",
        "20 GiB",
        "「postgres」",
        "Secrets Manager",
    ] {
        assert!(n[0].contains(word), "{word}");
    }
}

#[test]
fn エンジンのバージョンは固定せず_インターネットからも届かない() {
    let out = run(&load("rds_alone"));
    assert!(!out.code.contains("EngineVersion"));
    assert!(!out.code.contains("PubliclyAccessible: true"));
    // クラスターには公開の設定がない。インスタンスすべてに書く（2 + Aurora の 2 台 + 1 台）
    assert_eq!(out.code.matches("PubliclyAccessible: false").count(), 5);
    assert!(!out.code.contains("0.0.0.0/0"));
    assert!(notices(&out, "adjusted", "rds-1")[0].contains("既定のバージョン"));
}

#[test]
fn マルチ_az_の_mysql_は_ゾーンを指定しない() {
    let out = run(&load("rds_alone"));
    let db = block(&out, "Database2");
    assert!(db.contains("Engine: mysql") && db.contains("Port: \"3306\""));
    assert!(db.contains("MultiAZ: true"));
    // マルチ AZ とゾーンの指定は、一緒に書けない
    assert!(!db.contains("AvailabilityZone"));
}

#[test]
fn aurora_は_クラスターと_その中のインスタンスになる() {
    let out = run(&load("rds_alone"));
    let cluster = block(&out, "Database3");
    assert!(cluster.contains("Type: AWS::RDS::DBCluster"));
    for line in [
        "Engine: aurora-postgresql",
        "DBSubnetGroupName: !Ref Database3SubnetGroup",
        "- !GetAtt Database3SecurityGroup.GroupId",
        "Port: 5432",
        "StorageEncrypted: true",
    ] {
        assert!(cluster.contains(line), "{line}");
    }
    assert!(!cluster.contains("DBInstanceClass") && !cluster.contains("AllocatedStorage"));
    // マルチ AZ：2 台を、別々のゾーンに置く。1 台めは置かれたサブネット（2 つめ）のゾーン
    let (first, second) = (
        block(&out, "Database3Instance1"),
        block(&out, "Database3Instance2"),
    );
    assert!(first.contains("DBClusterIdentifier: !Ref Database3"));
    assert!(first.contains("AvailabilityZone: !Select [1, !GetAZs \"\"]"));
    assert!(second.contains("AvailabilityZone: !Select [0, !GetAZs \"\"]"));
    assert!(!first.contains("MultiAZ") && !first.contains("MasterUsername"));
    assert!(
        notices(&out, "adjusted", "rds-3")
            .iter()
            .any(|t| t.contains("インスタンス 2 台"))
    );

    // マルチ AZ でなければ 1 台
    assert!(block(&out, "Database4").contains("Engine: aurora-mysql"));
    assert!(block(&out, "Database4").contains("Port: 3306"));
    assert!(has(&out, "Database4Instance1") && !has(&out, "Database4Instance2"));
    assert!(block(&out, "Database4Instance1").contains("DBInstanceClass: db.r6g.large"));
}

#[test]
fn aurora_で使えないサイズは_使えるものに変えて_お知らせに出す() {
    let out = run(&load("rds_alone"));
    assert!(block(&out, "Database3Instance1").contains("DBInstanceClass: db.t4g.medium"));
    let n = notices(&out, "adjusted", "rds-3");
    assert!(
        n.iter()
            .any(|t| t.contains("db.t4g.micro から db.t4g.medium") && t.contains("Aurora")),
        "{n:?}"
    );
    // 変えていないものには出さない
    assert_eq!(notices(&out, "adjusted", "rds-4").len(), 1);

    for (from, to) in [
        ("db.t3.small", "db.t3.medium"),
        ("db.t2.micro", "db.t4g.medium"),
        ("db.t4g.xlarge", "db.t4g.large"),
        ("db.m6g.large", "db.t4g.medium"),
        ("db.serverless", "db.t4g.medium"),
        ("", "db.t4g.medium"),
        ("db.t4g.large", "db.t4g.large"),
        ("db.r7g.xlarge", "db.r7g.xlarge"),
    ] {
        let out = run(&one(2, json!({"engine": "Aurora MySQL", "class": from})));
        let line = format!("DBInstanceClass: {to}");
        assert!(block(&out, "Database1Instance1").contains(&line), "{from}");
        // 空欄を初期値にしたときは、変えたとは言わない
        let told = notices(&out, "adjusted", "rds-1").len() == 2;
        assert_eq!(told, from != to && !from.is_empty(), "{from}");
    }
}

#[test]
fn 形が違うサイズは_初期値にして_お知らせに出す() {
    let out = run(&one(2, json!({"engine": "MySQL", "class": "t4g.micro"})));
    assert!(block(&out, "Database1").contains("DBInstanceClass: db.t4g.micro"));
    assert!(
        notices(&out, "adjusted", "rds-1")
            .iter()
            .any(|t| t.contains("t4g.micro から db.t4g.micro"))
    );
    // 項目がなければ、どれも初期値
    let out = run(&one(2, json!({})));
    let db = block(&out, "Database1");
    assert!(db.contains("Engine: postgres") && db.contains("DBInstanceClass: db.t4g.micro"));
    assert_eq!(notices(&out, "adjusted", "rds-1").len(), 1);
}

#[test]
fn サブネットが_1_つのときは出さずに_もう_1_つ置くと出ると知らせる() {
    let mut g = one(1, json!({}));
    g.nodes.push(
        serde_json::from_value(json!({"id": "lambda-1", "kind": "lambda", "parent": "subnet-1"}))
            .unwrap(),
    );
    g.edges.push(
        serde_json::from_value(json!({"id": "e1", "source": "lambda-1", "target": "rds-1"}))
            .unwrap(),
    );
    let out = run(&g);
    assert!(!out.code.contains("AWS::RDS::"));
    assert!(!has(&out, "Database1SecurityGroup") && !has(&out, "Function1ToDatabase1Ingress"));
    let n = notices(&out, "pending", "rds-1");
    assert_eq!(n.len(), 1, "{n:?}");
    assert!(n[0].contains("プライベートのサブネットをもう 1 つ"));
    // 線も、同じお知らせに入る
    assert_eq!(notices(&out, "pending", "e1"), n);
}

#[test]
fn 箱の外に置いたときは出さずに_サブネットに置くと出ると知らせる() {
    let g: Graph = serde_json::from_value(json!({"nodes": [
        {"id": "rds-1", "kind": "rds", "title": "DB"},
        {"id": "lambda-1", "kind": "lambda"}
    ], "edges": [{"id": "e1", "source": "lambda-1", "target": "rds-1"}]}))
    .unwrap();
    let out = run(&g);
    assert!(!out.code.contains("AWS::RDS::") && !out.code.contains("Database1"));
    let n = notices(&out, "pending", "rds-1");
    assert_eq!(n.len(), 1, "{n:?}");
    assert!(n[0].contains("サブネットの箱に置くと出ます"));
    assert_eq!(notices(&out, "pending", "e1"), n);
}

#[test]
fn 処理の部品からの線は_穴と_接続先の環境変数と_パスワードを読む権限になる() {
    let out = run(&load("rds_wired"));
    let hole = block(&out, "Function1ToDatabase1Ingress");
    assert!(hole.contains("GroupId: !GetAtt Database1SecurityGroup.GroupId"));
    assert!(hole.contains("SourceSecurityGroupId: !GetAtt Function1SecurityGroup.GroupId"));
    assert!(hole.contains("FromPort: 5432") && hole.contains("ToPort: 5432"));
    // MySQL 系は 3306
    assert!(block(&out, "Function1ToDatabase2Ingress").contains("FromPort: 3306"));

    // 権限は、そのデータベースのパスワードを読むことだけ
    let policy = block(&out, "Function1ToDatabase1Policy");
    assert!(policy.contains("Action: secretsmanager:GetSecretValue"));
    assert!(policy.contains("Resource: !GetAtt Database1.MasterUserSecret.SecretArn"));
    assert!(!policy.contains("\"*\""));
    let p = out.permissions.iter().find(|p| p.edge == "e1").unwrap();
    assert_eq!((p.who.as_str(), p.what.as_str()), ("lambda-1", "rds-1"));
    assert_eq!(p.actions, ["secretsmanager:GetSecretValue"]);
    // 読むだけの線でも、接続にはパスワードが要る
    let p = out.permissions.iter().find(|p| p.edge == "e2").unwrap();
    assert_eq!(p.verbs, ["read"]);
    assert_eq!(p.actions, ["secretsmanager:GetSecretValue"]);

    // 相手が 2 つあるので、環境変数に相手の ID が付く
    let f = block(&out, "Function1");
    for line in [
        "DB_HOST_DATABASE1: !GetAtt Database1.Endpoint.Address",
        "DB_PORT_DATABASE1: !GetAtt Database1.Endpoint.Port",
        "DB_SECRET_ARN_DATABASE1: !GetAtt Database1.MasterUserSecret.SecretArn",
        "DB_HOST_DATABASE2: !GetAtt Database2.Endpoint.Address",
        // 読み取り用の入口は、2 台ある Aurora だけ
        "DB_READER_HOST_DATABASE2: !GetAtt Database2.ReadEndpoint.Address",
        "DB_SECRET_ARN_DATABASE2: !GetAtt Database2.MasterUserSecret.SecretArn",
    ] {
        assert!(f.contains(line), "{line}");
    }
    assert!(!f.contains("DB_READER_HOST_DATABASE1"));
    // NAT ゲートウェイがあるので、パスワードを読みに外へ出られる
    assert!(notices(&out, "pending", "e1").is_empty());
}

#[test]
fn 箱の外の関数からの線は_コードに出さずに知らせる() {
    let out = run(&load("rds_wired"));
    assert!(!has(&out, "Function2ToDatabase1Ingress") && !has(&out, "Function2ToDatabase1Policy"));
    assert!(!block(&out, "Function2").contains("DB_HOST"));
    assert!(out.permissions.iter().all(|p| p.edge != "e3"));
    let n = notices(&out, "pending", "e3");
    assert_eq!(n.len(), 1, "{n:?}");
    assert!(n[0].contains("「集計」が VPC の外にあり"));
}

#[test]
fn 外への出口がない関数には_パスワードを読みに行けないと知らせる() {
    let mut g = load("rds_wired");
    g.nodes.retain(|n| n.kind != "natgw");
    let out = run(&g);
    // 線のコードは、そのまま出す
    assert!(has(&out, "Function1ToDatabase1Ingress") && has(&out, "Function1ToDatabase1Policy"));
    let n = notices(&out, "pending", "e1");
    assert_eq!(n.len(), 1, "{n:?}");
    assert!(n[0].contains("Secrets Manager") && n[0].contains("NAT ゲートウェイ"));
    assert!(!out.code.contains("AWS::EC2::NatGateway") && !out.code.contains("VPCEndpoint"));
}

#[test]
fn パブリックのサブネットに置いても_インターネットからは届かない() {
    let mut g = one(2, json!({}));
    for n in g.nodes.iter_mut().filter(|n| n.kind == "subnet") {
        n.props.insert("scope".into(), json!("パブリック"));
    }
    let out = run(&g);
    assert!(block(&out, "Database1").contains("PubliclyAccessible: false"));
    assert!(!out.code.contains("AWS::EC2::SecurityGroupIngress"));
    assert!(notices(&out, "adjusted", "rds-1")[0].contains("インターネットからは届かない設定"));
}

#[test]
fn data_api_は_伝えられなければ有効にしない() {
    let out = run(&load("rds_alone"));
    assert!(!out.code.contains("EnableHttpEndpoint"));
}

#[test]
fn 英語を選ぶと_お知らせが英語になる() {
    let mut g = load("rds_wired");
    g.lang = "en".into();
    g.nodes.retain(|n| n.kind != "natgw");
    let out = run(&g);
    assert!(!out.notices.is_empty());
    for n in &out.notices {
        assert!(
            !n.text.contains('。') && !n.text.contains('「'),
            "{}",
            n.text
        );
    }
    assert!(notices(&out, "adjusted", "rds-1")[0].starts_with("Added what \"注文 DB\" needs"));
    assert!(notices(&out, "pending", "e1")[0].contains("cannot read the password"));
    let mut g = one(1, json!({"engine": "Aurora MySQL"}));
    g.lang = "en".into();
    assert!(notices(&run(&g), "pending", "rds-1")[0].contains("one more private subnet"));
}
