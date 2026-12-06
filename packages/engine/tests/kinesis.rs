use engine::model::Graph;
use engine::{build, generate};

fn load(name: &str) -> Graph {
    let path = format!("{}/tests/graphs/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn ストリームは_容量の選び方どおりに出て_暗号化される() {
    let out = generate(&load("kinesis_alone"));
    assert_eq!(out.code.matches("Type: AWS::Kinesis::Stream").count(), 2);
    assert_eq!(out.code.matches("StreamMode: ON_DEMAND").count(), 1);
    assert_eq!(out.code.matches("StreamMode: PROVISIONED").count(), 1);
    // シャードの数は、プロビジョンドのときだけ
    assert_eq!(out.code.matches("ShardCount: 1").count(), 1);
    assert_eq!(out.code.matches("KeyId: alias/aws/kinesis").count(), 2);
    assert!(out.notices.is_empty());
    assert!(out.permissions.is_empty());
}

#[test]
fn 処理の部品からストリームへの線は_向きに合った権限と名前になる() {
    let out = generate(&load("kinesis_wired"));
    let write = out.permissions.iter().find(|p| p.edge == "e1").unwrap();
    assert_eq!(write.verbs, ["write"]);
    assert_eq!(write.actions, ["kinesis:PutRecord", "kinesis:PutRecords"]);
    let read = out.permissions.iter().find(|p| p.edge == "e2").unwrap();
    assert_eq!(read.verbs, ["read"]);
    assert!(read.actions.iter().all(|a| !a.contains("Put")));
    assert!(out.code.contains("STREAM_NAME: !Ref Stream1"));
    // 同じ種類の相手が 2 つあるので、環境変数に相手の ID が付く
    assert!(out.code.contains("STREAM_NAME_STREAM2: !Ref Stream2"));
}

#[test]
fn ストリームから関数への線は_読む権限とイベントの受け渡しになる() {
    let g = load("kinesis_wired");
    let out = generate(&g);
    let p = out.permissions.iter().find(|p| p.edge == "e3").unwrap();
    assert_eq!((p.who.as_str(), p.what.as_str()), ("lambda-2", "kinesis-1"));
    assert_eq!(p.verbs, ["stream"]);
    assert!(p.actions.iter().all(|a| !a.contains("Put")));
    let lines: Vec<&str> = out.code.lines().collect();
    let b = out
        .blocks
        .iter()
        .find(|b| b.id == "Stream1ToFunction2Mapping")
        .unwrap();
    let text = lines[b.start..b.end].join("\n");
    assert!(text.contains("EventSourceArn: !GetAtt Stream1.Arn"));
    assert!(text.contains("StartingPosition: LATEST"));
    // 権限が付いてから作る
    assert!(text.contains("- Stream1ToFunction2Policy"));
    assert_eq!(build::cycle(&build::build(&g).resources), None);
}

#[test]
fn テーブルからストリームへの線は_テーブルの設定になる() {
    let out = generate(&load("kinesis_wired"));
    assert!(out.code.contains("KinesisStreamSpecification:"));
    assert!(out.code.contains("StreamArn: !GetAtt Stream2.Arn"));
    let p = out.permissions.iter().find(|p| p.edge == "e4").unwrap();
    assert_eq!(
        (p.who.as_str(), p.what.as_str()),
        ("dynamodb-1", "kinesis-2")
    );
    assert_eq!(p.resource, "Table1");
    // 設定の行は、線から来たものとして印が付く
    let lines: Vec<&str> = out.code.lines().collect();
    let mark = out.marks.iter().find(|m| m.owner == "e4").unwrap();
    assert!(
        lines[mark.start..mark.end]
            .iter()
            .any(|l| l.contains("Stream2.Arn"))
    );
    // 関数への線（DynamoDB のストリーム）は、そのまま残る
    assert!(out.code.contains("StreamViewType: NEW_AND_OLD_IMAGES"));
    assert!(out.code.contains("Table1ToFunction2Mapping:"));
}

#[test]
fn テーブルからの_2_つめのストリームは_出さずにお知らせする() {
    let out = generate(&load("kinesis_wired"));
    assert!(!out.code.contains("Stream3.Arn"));
    assert!(out.permissions.iter().all(|p| p.edge != "e6"));
    let n = out.notices.iter().find(|n| n.ids == ["e6"]).unwrap();
    assert_eq!(n.kind, "pending");
    assert!(n.text.contains("1 つだけ") && n.text.contains("「変更」"));
    let mut en = load("kinesis_wired");
    en.lang = "en".into();
    let out = generate(&en);
    let n = out.notices.iter().find(|n| n.ids == ["e6"]).unwrap();
    assert!(n.text.starts_with("The line from \"orders\""));
}
