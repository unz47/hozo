use engine::model::Graph;
use engine::{build, generate};

fn load(name: &str) -> Graph {
    let path = format!("{}/tests/graphs/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// 部品 1 つだけの図。`props` は項目の値。
fn single(props: &str, parent: bool) -> Graph {
    let (vpc, inside) = if parent {
        (
            r#"{"id": "vpc-1", "kind": "vpc", "title": "VPC"},"#,
            r#", "parent": "vpc-1""#,
        )
    } else {
        ("", "")
    };
    let text = format!(
        r#"{{"nodes": [{vpc} {{"id": "apprunner-1", "kind": "apprunner", "title": "受付", "props": {props}{inside}}}], "edges": []}}"#
    );
    serde_json::from_str(&text).unwrap()
}

/// 論理 ID `id` のリソースの行（次の空行まで）。
fn block(code: &str, id: &str) -> String {
    let start = code.find(&format!("\n  {id}:\n")).unwrap();
    let rest = &code[start + 1..];
    rest[..rest.find("\n\n").unwrap_or(rest.len())].to_string()
}

#[test]
fn 置いただけで_サービスと_2_つのロールと_イメージのパラメータが出る() {
    let out = generate(&load("apprunner_only"));
    let service = block(&out.code, "Service1");
    assert!(service.contains("Type: AWS::AppRunner::Service"));
    assert!(service.contains("ImageIdentifier: !Ref Service1Image"));
    assert!(service.contains("ImageRepositoryType: ECR"));
    assert!(service.contains("AccessRoleArn: !GetAtt Service1AccessRole.Arn"));
    assert!(service.contains("InstanceRoleArn: !GetAtt Service1InstanceRole.Arn"));
    assert!(service.contains("Cpu: \"256\""));
    assert!(service.contains("Memory: \"512\""));
    // 線がなければ、環境変数の欄は出ない
    assert!(!service.contains("RuntimeEnvironmentVariables"));
    assert!(
        out.code
            .contains("Parameters:\n  Service1Image:\n    Type: String")
    );
    // ロールごとに、引き受けるサービスが違う
    assert!(block(&out.code, "Service1InstanceRole").contains("tasks.apprunner.amazonaws.com"));
    let access = block(&out.code, "Service1AccessRole");
    assert!(access.contains("build.apprunner.amazonaws.com"));
    assert!(access.contains("AWSAppRunnerServicePolicyForECRAccess"));
    assert_eq!(out.blocks.len(), 3);
    assert!(out.permissions.is_empty());
}

#[test]
fn イメージをパラメータにしたことと_公開の_url_が付くことを_お知らせに出す() {
    let out = generate(&load("apprunner_only"));
    let adjusted: Vec<_> = out
        .notices
        .iter()
        .filter(|n| n.kind == "adjusted")
        .collect();
    assert_eq!(adjusted.len(), 2);
    assert!(
        adjusted[0].text.contains("Service1Image")
            && adjusted[0].text.contains("Service1AccessRole")
    );
    assert!(adjusted[1].text.contains("公開の URL"));
    assert!(adjusted.iter().all(|n| n.ids == ["apprunner-1"]));
    assert!(out.notices.iter().all(|n| n.kind != "pending"));
}

#[test]
fn 線のポリシーは_インスタンスロールに付く() {
    let out = generate(&load("apprunner_wired"));
    for target in ["Table1", "Table2", "Bucket1", "Queue1"] {
        let policy = block(&out.code, &format!("Service1To{target}Policy"));
        assert!(
            policy.contains("Roles:\n        - !Ref Service1InstanceRole"),
            "{target}"
        );
    }
    assert!(block(&out.code, "Service2ToBucket1Policy").contains("- !Ref Service2InstanceRole"));
    // イメージを取り出すロールには、線の権限を付けない
    assert!(!out.code.contains("- !Ref Service1AccessRole"));
    assert!(!out.code.contains("- !Ref Service1Role"));
    // 「誰が」は App Runner、権限を書いているのは線のポリシー
    let mine: Vec<_> = out
        .permissions
        .iter()
        .filter(|p| p.who == "apprunner-1")
        .collect();
    assert_eq!(mine.len(), 4);
    let queue = mine.iter().find(|p| p.edge == "e5").unwrap();
    assert_eq!(
        (queue.what.as_str(), queue.resource.as_str()),
        ("sqs-1", "Service1ToQueue1Policy")
    );
    assert_eq!(queue.actions, ["sqs:SendMessage"]);
}

#[test]
fn 線の読み書きの向きが_権限に出る() {
    let out = generate(&load("apprunner_wired"));
    // 読むだけ
    let table = block(&out.code, "Service1ToTable2Policy");
    assert!(table.contains("dynamodb:GetItem") && !table.contains("dynamodb:PutItem"));
    let read = block(&out.code, "Service2ToBucket1Policy");
    assert!(read.contains("s3:GetObject") && !read.contains("s3:PutObject"));
    // 書くだけ
    let write = block(&out.code, "Service1ToBucket1Policy");
    assert!(write.contains("s3:PutObject") && !write.contains("s3:GetObject"));
    assert!(!out.code.contains("Resource: \"*\""));
}

#[test]
fn 線の環境変数は_サービスの設定に入る() {
    let out = generate(&load("apprunner_wired"));
    let service = block(&out.code, "Service1");
    assert!(service.contains("RuntimeEnvironmentVariables:"));
    // 同じ種類の相手が 2 つあるので、名前に相手の ID が付く
    for (name, target) in [
        ("TABLE_NAME_TABLE1", "Table1"),
        ("TABLE_NAME_TABLE2", "Table2"),
        ("BUCKET_NAME", "Bucket1"),
        ("QUEUE_URL", "Queue1"),
    ] {
        let item = format!("- Name: {name}\n                Value: !Ref {target}");
        assert!(service.contains(&item), "{name}");
    }
    // ほかの処理の部品の環境変数は混ざらない
    assert_eq!(block(&out.code, "Service2").matches("- Name:").count(), 1);
    assert!(block(&out.code, "Function1").contains("TABLE_NAME: !Ref Table1"));
    // 名前と値の 2 行が、線から来たものとして印が付く
    let mark = out.marks.iter().find(|m| m.owner == "e5").unwrap();
    let lines: Vec<&str> = out.code.lines().collect();
    assert!(lines[mark.start].contains("- Name: QUEUE_URL"));
    assert!(lines[mark.start + 1].contains("Value: !Ref Queue1"));
    assert_eq!(mark.end, mark.start + 2);
}

#[test]
fn 待ちあいにならない() {
    let built = build::build(&load("apprunner_wired"));
    assert_eq!(build::cycle(&built.resources), None);
    // 環境変数は 1 つも外れていない
    let out = generate(&load("apprunner_wired"));
    assert!(out.notices.iter().all(|n| !n.text.contains("環境変数")));
}

#[test]
fn メモリが_cpu_に合わないときは_頼まれた量を下回らない値に合わせて_お知らせに出す() {
    let out = generate(&load("apprunner_wired"));
    // 1 vCPU に 512 MB → 2048 MB
    let one = block(&out.code, "Service1");
    assert!(one.contains("Cpu: \"1024\"") && one.contains("Memory: \"2048\""));
    let notice = out
        .notices
        .iter()
        .find(|n| n.text.contains("512 MB から 2048 MB"))
        .unwrap();
    assert_eq!(
        (notice.kind, notice.ids.as_slice()),
        ("adjusted", &["apprunner-1".to_string()][..])
    );
    assert!(notice.text.contains("2048 MB・3072 MB・4096 MB"));
    // 2 vCPU に 8192 MB → 上限の 6144 MB
    let two = block(&out.code, "Service2");
    assert!(two.contains("Cpu: \"2048\"") && two.contains("Memory: \"6144\""));
    assert!(
        out.notices
            .iter()
            .any(|n| n.text.contains("8192 MB から 6144 MB"))
    );
}

#[test]
fn cpu_とメモリの組み合わせを_ひととおり確かめる() {
    let cases = [
        (r#"{}"#, "256", "512", false),
        (
            r#"{"cpu": "0.25 vCPU", "memory": "1024"}"#,
            "256",
            "1024",
            false,
        ),
        (
            r#"{"cpu": "0.25 vCPU", "memory": "700"}"#,
            "256",
            "1024",
            true,
        ),
        (
            r#"{"cpu": "0.5 vCPU", "memory": "512"}"#,
            "512",
            "1024",
            true,
        ),
        (r#"{"cpu": "1 vCPU", "memory": 3000}"#, "1024", "3072", true),
        (
            r#"{"cpu": "2 vCPU", "memory": "4096"}"#,
            "2048",
            "4096",
            false,
        ),
        // 読めない値は、初期値（0.25 vCPU、512 MB）にする
        (
            r#"{"cpu": "16 vCPU", "memory": "たくさん"}"#,
            "256",
            "512",
            false,
        ),
    ];
    for (props, cpu, memory, adjusted) in cases {
        let out = generate(&single(props, false));
        let service = block(&out.code, "Service1");
        assert!(service.contains(&format!("Cpu: \"{cpu}\"")), "{props}");
        assert!(
            service.contains(&format!("Memory: \"{memory}\"")),
            "{props}"
        );
        let told = out.notices.iter().any(|n| n.text.contains("のメモリを"));
        assert_eq!(told, adjusted, "{props}");
    }
}

#[test]
fn コードにならない相手からの線は_何も足さない() {
    let out = generate(&load("apprunner_wired"));
    assert!(out.permissions.iter().all(|p| p.edge != "e1"));
    assert!(
        out.notices
            .iter()
            .all(|n| !n.ids.contains(&"user-1".to_string()))
    );
}

#[test]
fn 箱の中に置くと_vpc_の設定がまだ出ないことを_お知らせに出す() {
    let out = generate(&single("{}", true));
    assert!(
        out.notices.iter().any(|n| n.kind == "pending"
            && n.ids == ["apprunner-1"]
            && n.text.contains("VPC の設定"))
    );
    assert!(out.code.contains("Type: AWS::AppRunner::Service"));
}

#[test]
fn 英語を選ぶと_コメントとお知らせが英語になり_中身は変わらない() {
    let mut graph = load("apprunner_wired");
    graph.lang = "en".into();
    let en = generate(&graph);
    let ja = generate(&load("apprunner_wired"));
    assert!(en.code.contains("# Instance role for 受付"));
    assert!(en.code.contains("to pull its image from ECR"));
    assert!(
        en.notices
            .iter()
            .any(|n| n.text.starts_with("The container image for"))
    );
    assert!(
        en.notices
            .iter()
            .any(|n| n.text.starts_with("Changed the memory of"))
    );
    assert!(en.notices.iter().any(|n| n.text.contains("public URL")));
    assert!(en.notices.iter().all(|n| !n.text.contains('「')));
    assert_eq!(en.blocks.len(), ja.blocks.len());
    assert_eq!(en.code.lines().count(), ja.code.lines().count());
    assert_eq!(en.notices.len(), ja.notices.len());
}
