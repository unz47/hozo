use engine::model::{Graph, Output};
use engine::{build, generate};

fn load(name: &str) -> Graph {
    let path = format!("{}/tests/graphs/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// 論理 ID `id` のリソースの行。
fn block(out: &Output, id: &str) -> String {
    let b = out.blocks.iter().find(|b| b.id == id).unwrap();
    let lines: Vec<&str> = out.code.lines().collect();
    lines[b.start..b.end].join("\n")
}

fn has(out: &Output, id: &str) -> bool {
    out.blocks.iter().any(|b| b.id == id)
}

#[test]
fn トピックだけを置くと_トピックだけが出る() {
    let out = generate(&load("sns_alone"));
    assert_eq!(out.blocks.len(), 2);
    assert!(block(&out, "Topic1").contains("Type: AWS::SNS::Topic"));
    assert!(!block(&out, "Topic1").contains("FifoTopic"));
    assert!(block(&out, "Topic2").contains("FifoTopic: true"));
    assert!(out.notices.is_empty());
}

#[test]
fn 関数からトピックへの線は_発行の権限と環境変数になる() {
    let out = generate(&load("sns_wired"));
    let policy = block(&out, "Function1ToTopic1Policy");
    assert!(policy.contains("Action: sns:Publish"));
    assert!(policy.contains("Resource: !Ref Topic1"));
    // 同じ種類の相手が 2 つあるので、環境変数に相手の ID が付く
    assert!(out.code.contains("TOPIC_ARN_TOPIC1: !Ref Topic1"));
    assert!(out.code.contains("TOPIC_ARN_TOPIC2: !Ref Topic2"));
    let p = out.permissions.iter().find(|p| p.edge == "e1").unwrap();
    assert_eq!(p.verbs, ["send"]);
    assert_eq!(p.actions, ["sns:Publish"]);
}

#[test]
fn トピックから関数への線は_呼び出し許可と購読になる() {
    let out = generate(&load("sns_wired"));
    let permission = block(&out, "Topic1ToFunction2Permission");
    assert!(permission.contains("Principal: sns.amazonaws.com"));
    assert!(permission.contains("SourceArn: !Ref Topic1"));
    let sub = block(&out, "Topic1ToFunction2Subscription");
    assert!(sub.contains("Protocol: lambda"));
    assert!(sub.contains("Endpoint: !GetAtt Function2.Arn"));
    assert!(sub.contains("- Topic1ToFunction2Permission"));
}

#[test]
fn トピックからキューへの線は_そのトピックだけを許すポリシーと購読になる() {
    let out = generate(&load("sns_wired"));
    // キューのポリシーは 1 つ。2 つのトピックからの許可が、上書きしあわずに並ぶ
    let policy = block(&out, "Queue1Policy");
    assert!(policy.contains("Service: sns.amazonaws.com"));
    assert!(policy.contains("\"aws:SourceArn\": !Ref Topic1"));
    assert!(policy.contains("\"aws:SourceArn\": !Ref Topic2"));
    assert_eq!(out.code.matches("AWS::SQS::QueuePolicy").count(), 2);
    let sub = block(&out, "Topic1ToQueue1Subscription");
    assert!(sub.contains("Protocol: sqs"));
    assert!(sub.contains("- Queue1Policy"));
    // FIFO のトピックは、FIFO のキューにも、ふつうのキューにも届けられる
    assert!(has(&out, "Topic2ToQueue2Subscription"));
    assert!(has(&out, "Topic2ToQueue1Subscription"));
}

#[test]
fn バケットからトピックへの許可は_トピックごとに_1_つにまとまる() {
    let out = generate(&load("sns_wired"));
    // トピックのポリシーは 1 つしか持てないので、線ごとには出さない
    let policies = out
        .blocks
        .iter()
        .filter(|b| b.typ == "AWS::SNS::TopicPolicy");
    assert_eq!(policies.count(), 1);
    let policy = block(&out, "Topic1Policy");
    assert_eq!(policy.matches("Service: s3.amazonaws.com").count(), 1);
    assert!(policy.contains("\"aws:SourceAccount\": !Ref AWS::AccountId"));
    // 2 つのバケットの線が、どちらも同じ許可を指す
    for edge in ["e5", "e6"] {
        assert!(out.marks.iter().any(|m| m.owner == edge));
        let p = out.permissions.iter().find(|p| p.edge == edge).unwrap();
        assert_eq!(p.resource, "Topic1Policy");
    }
    // バケットの通知は、許可ができてから作る
    let bucket = block(&out, "Bucket1");
    assert!(bucket.contains("TopicConfigurations:"));
    assert!(bucket.contains("Topic: !Ref Topic1"));
    assert!(bucket.contains("- Topic1Policy"));
}

#[test]
fn fifo_のせいで届けられない線は_出さずに_お知らせに書く() {
    let out = generate(&load("sns_wired"));
    // FIFO のトピック → 関数、ふつうのトピック → FIFO のキュー、バケット → FIFO のトピック
    assert!(!has(&out, "Topic2ToFunction2Subscription"));
    assert!(!has(&out, "Topic1ToQueue2Subscription"));
    assert!(!has(&out, "Topic2Policy"));
    for edge in ["e9", "e10", "e11"] {
        let n = out.notices.iter().find(|n| n.ids == [edge]).unwrap();
        assert_eq!(n.kind, "pending");
        assert!(n.text.contains("FIFO"), "{}", n.text);
    }
    assert_eq!(out.notices.len(), 3);
}

#[test]
fn トピックと関数が互いにつながっていても_待ちあいにならない() {
    let g = load("sns_wired");
    assert_eq!(build::cycle(&build::build(&g).resources), None);
    // 注文 → SNS → 注文
    let out = generate(&g);
    assert!(has(&out, "Topic1ToFunction1Subscription"));
    assert!(out.code.contains("TOPIC_ARN_TOPIC1"));
}

#[test]
fn 英語を選ぶと_トピックのお知らせとコメントが英語になる() {
    let mut g = load("sns_wired");
    g.lang = "en".into();
    let out = generate(&g);
    assert!(out.code.contains("# Who may publish to SNS"));
    assert!(
        out.notices
            .iter()
            .all(|n| n.text.starts_with("The line from"))
    );
}
