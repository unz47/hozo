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
fn イベントはバスになり_相手のないスケジュールは_お知らせになる() {
    let out = generate(&load("eventbridge_alone"));
    assert_eq!(out.blocks.len(), 1);
    assert!(block(&out, "Bus1").contains("Type: AWS::Events::EventBus"));
    assert!(block(&out, "Bus1").contains("Name: !Sub \"${AWS::StackName}-Bus1\""));
    assert_eq!(out.notices.len(), 1);
    assert_eq!(out.notices[0].kind, "pending");
    assert_eq!(out.notices[0].ids, ["eventbridge-2"]);
    assert!(out.notices[0].text.contains("つなぐと"));
}

#[test]
fn 関数からバスへの線は_送る権限と環境変数になる() {
    let out = generate(&load("eventbridge_wired"));
    let policy = block(&out, "Function1ToBus1Policy");
    assert!(policy.contains("Action: events:PutEvents"));
    assert!(policy.contains("Resource: !GetAtt Bus1.Arn"));
    assert!(out.code.contains("EVENT_BUS_NAME_BUS1: !Ref Bus1"));
    let p = out.permissions.iter().find(|p| p.edge == "e1").unwrap();
    assert_eq!(p.verbs, ["send"]);
}

#[test]
fn バスから関数への線は_ルールと_そのルールだけを許す呼び出し許可になる() {
    let out = generate(&load("eventbridge_wired"));
    let rule = block(&out, "Bus1ToFunction2Rule");
    assert!(rule.contains("EventBusName: !Ref Bus1"));
    assert!(rule.contains("EventPattern:"));
    assert!(rule.contains("Arn: !GetAtt Function2.Arn"));
    assert!(!rule.contains("RoleArn"));
    let permission = block(&out, "Bus1ToFunction2Permission");
    assert!(permission.contains("Principal: events.amazonaws.com"));
    assert!(permission.contains("SourceArn: !GetAtt Bus1ToFunction2Rule.Arn"));
}

#[test]
fn バスからキューとトピックへの線は_ルールと_送るだけのロールになる() {
    let out = generate(&load("eventbridge_wired"));
    let role = block(&out, "Bus1ToQueue1Role");
    assert!(role.contains("Service: events.amazonaws.com"));
    assert!(role.contains("\"aws:SourceAccount\": !Ref AWS::AccountId"));
    assert!(role.contains("Action: sqs:SendMessage"));
    assert!(role.contains("Resource: !GetAtt Queue1.Arn"));
    assert!(block(&out, "Bus1ToQueue1Rule").contains("RoleArn: !GetAtt Bus1ToQueue1Role.Arn"));
    // FIFO のキューには、グループを指定する
    assert!(block(&out, "Bus1ToQueue2Rule").contains("MessageGroupId: Bus1"));
    assert!(!block(&out, "Bus1ToQueue1Rule").contains("MessageGroupId"));
    let role = block(&out, "Bus1ToTopic1Role");
    assert!(role.contains("Action: sns:Publish"));
    assert!(role.contains("Resource: !Ref Topic1"));
    // キューやトピックの側のポリシーは使わない（線ごとに出すと上書きしあう）
    assert!(out.blocks.iter().all(|b| b.typ != "AWS::SQS::QueuePolicy"));
    assert!(out.blocks.iter().all(|b| b.typ != "AWS::SNS::TopicPolicy"));
    let p = out.permissions.iter().find(|p| p.edge == "e5").unwrap();
    assert_eq!(
        (p.who.as_str(), p.what.as_str()),
        ("eventbridge-1", "sns-1")
    );
    assert_eq!(p.actions, ["sns:Publish"]);
    assert_eq!(p.resource, "Bus1ToTopic1Role");
}

#[test]
fn fifo_のトピックへの線は_出さずに_お知らせに書く() {
    let out = generate(&load("eventbridge_wired"));
    assert!(!has(&out, "Bus1ToTopic2Rule"));
    let n = out.notices.iter().find(|n| n.ids == ["e6"]).unwrap();
    assert_eq!(n.kind, "pending");
}

#[test]
fn バケットからバスへの線は_通知の設定と_送り直すルールになる() {
    let out = generate(&load("eventbridge_wired"));
    assert!(block(&out, "Bucket1").contains("EventBridgeEnabled: true"));
    let rule = block(&out, "Bucket1ToBus1Rule");
    // 既定のバスに置くので、バスの名前は書かない
    assert!(!rule.contains("EventBusName"));
    assert!(rule.contains("- aws.s3"));
    assert!(rule.contains("- !Ref Bucket1"));
    assert!(rule.contains("Arn: !GetAtt Bus1.Arn"));
    let role = block(&out, "Bucket1ToBus1Role");
    assert!(role.contains("Action: events:PutEvents"));
    assert!(role.contains("Resource: !GetAtt Bus1.Arn"));
    let n = out.notices.iter().find(|n| n.ids == ["e7"]).unwrap();
    assert_eq!(n.kind, "adjusted");
    assert!(n.text.contains("既定のバス"));
}

#[test]
fn スケジュールは_バスを出さず_間隔で動くルールになる() {
    let out = generate(&load("eventbridge_wired"));
    assert!(!has(&out, "Bus2"));
    assert!(!out.code.contains("Bus2.Arn") && !out.code.contains("!Ref Bus2"));
    let rule = block(&out, "Bus2ToFunction2Rule");
    assert!(rule.contains("ScheduleExpression: \"rate(1 day)\""));
    assert!(!rule.contains("EventBusName") && !rule.contains("EventPattern"));
    assert!(block(&out, "Bus2ToQueue1Rule").contains("RoleArn: !GetAtt Bus2ToQueue1Role.Arn"));
    // 間隔を補ったことを知らせる
    let n = out
        .notices
        .iter()
        .find(|n| n.ids[0] == "eventbridge-2")
        .unwrap();
    assert_eq!(n.kind, "adjusted");
    assert!(n.text.contains("rate(1 day)"));
}

#[test]
fn 間隔の項目があれば_その値を使い_お知らせは出さない() {
    let mut g = load("eventbridge_wired");
    let node = g
        .nodes
        .iter_mut()
        .find(|n| n.id == "eventbridge-2")
        .unwrap();
    node.props
        .insert("schedule".into(), "cron(0 22 * * ? *)".into());
    let out = generate(&g);
    assert!(
        out.code
            .contains("ScheduleExpression: \"cron(0 22 * * ? *)\"")
    );
    assert!(out.notices.iter().all(|n| n.ids[0] != "eventbridge-2"));
}

#[test]
fn スケジュールへイベントを送る線は_出さずに_お知らせに書く() {
    let out = generate(&load("eventbridge_wired"));
    assert!(!has(&out, "Function1ToBus2Policy"));
    assert!(!has(&out, "Bucket1ToBus2Rule"));
    for edge in ["e10", "e11"] {
        let n = out.notices.iter().find(|n| n.ids == [edge]).unwrap();
        assert_eq!(n.kind, "pending");
        assert!(n.text.contains("スケジュール"));
    }
}

#[test]
fn すべてのイベントを渡すことを_バスごとに_1_回知らせる() {
    let out = generate(&load("eventbridge_wired"));
    let all: Vec<_> = out
        .notices
        .iter()
        .filter(|n| n.text.contains("EventPattern"))
        .collect();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].kind, "adjusted");
    assert_eq!(all[0].ids[0], "eventbridge-1");
}

#[test]
fn バスと関数が互いにつながっていても_待ちあいにならない() {
    let g = load("eventbridge_wired");
    assert_eq!(build::cycle(&build::build(&g).resources), None);
    // 注文 → EventBridge → 注文
    let out = generate(&g);
    assert!(has(&out, "Bus1ToFunction1Rule"));
    assert!(out.code.contains("EVENT_BUS_NAME_BUS1"));
}

#[test]
fn 英語を選ぶと_バスのお知らせが英語になる() {
    let mut g = load("eventbridge_wired");
    g.lang = "en".into();
    let out = generate(&g);
    assert_eq!(out.notices.len(), 6);
    // 呼び名は図のままなので、日本語の文の印（。と「）がないことで確かめる
    for n in &out.notices {
        assert!(
            !n.text.contains('。') && !n.text.contains('「'),
            "{}",
            n.text
        );
    }
}
