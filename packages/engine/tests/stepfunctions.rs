use engine::model::Graph;
use engine::{build, generate};

fn load(name: &str) -> Graph {
    let path = format!("{}/tests/graphs/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// 論理 ID `id` のリソースの行。
fn block<'a>(out: &'a engine::model::Output, id: &str) -> Vec<&'a str> {
    let b = out.blocks.iter().find(|b| b.id == id).unwrap();
    out.code.lines().collect::<Vec<_>>()[b.start..b.end].to_vec()
}

#[test]
fn 相手のないステートマシンは_何もしないステップ1つで出す() {
    let out = generate(&load("stepfunctions_alone"));
    let machine = block(&out, "StateMachine1").join("\n");
    assert!(machine.contains("Type: AWS::StepFunctions::StateMachine"));
    assert!(machine.contains("StateMachineType: STANDARD"));
    assert!(machine.contains("RoleArn: !GetAtt StateMachine1Role.Arn"));
    assert!(machine.contains("StartAt: Start"));
    assert!(machine.contains("Type: Pass"));
    assert!(!machine.contains("DependsOn"));
    // ロールは、ステートマシンのサービスだけが、同じアカウントから使える
    let role = block(&out, "StateMachine1Role").join("\n");
    assert!(role.contains("Service: states.amazonaws.com"));
    assert!(role.contains("\"aws:SourceAccount\": !Ref AWS::AccountId"));
    assert!(out.permissions.is_empty());
    assert!(
        out.notices
            .iter()
            .any(|n| n.kind == "adjusted" && n.text.contains("何もしないステップ"))
    );
}

#[test]
fn つないだ相手を_線の順に呼ぶ定義になる() {
    let out = generate(&load("stepfunctions_flow"));
    let machine = block(&out, "StateMachine1");
    let at = |text: &str| machine.iter().position(|l| l.trim() == text).unwrap();
    assert!(machine.contains(&"        StartAt: Function2"));
    // 未対応の相手（ecs）は飛ばして、残りを線の順につなぐ
    let order = [
        "Function2:",
        "Next: Table1",
        "Table1:",
        "Next: Queue1",
        "Queue1:",
        "Next: Queue2",
        "Queue2:",
        "Next: Model1",
        "Model1:",
        "Next: Function1",
        "Function1:",
        "End: true",
    ];
    let lines: Vec<usize> = order.iter().map(|t| at(t)).collect();
    assert!(lines.windows(2).all(|w| w[0] < w[1]), "{lines:?}");
    assert_eq!(
        machine.iter().filter(|l| l.contains("End: true")).count(),
        1
    );
    let text = machine.join("\n");
    assert!(text.contains("FunctionName: !GetAtt Function2.Arn"));
    assert!(text.contains("QueueUrl: !Ref Queue1"));
    assert!(text.contains("ModelId: amazon.nova-lite-v1:0"));
    // お知らせに、呼ぶ順が出る
    let notice = out
        .notices
        .iter()
        .find(|n| {
            n.kind == "adjusted" && n.ids.first().map(String::as_str) == Some("stepfunctions-1")
        })
        .unwrap();
    assert!(
        notice
            .text
            .contains("「在庫」、「注文」、「発送」、「記録」、「要約」、「受付」")
    );
    assert!(!notice.ids.contains(&"e4".to_string()));
}

#[test]
fn ステップごとに_その相手だけを呼べるポリシーが付く() {
    let out = generate(&load("stepfunctions_flow"));
    let expect = [
        (
            "e2",
            "invoke",
            "lambda:InvokeFunction",
            "Resource: !GetAtt Function2.Arn",
        ),
        (
            "e3",
            "write",
            "dynamodb:PutItem",
            "Resource: !GetAtt Table1.Arn",
        ),
        (
            "e5",
            "send",
            "sqs:SendMessage",
            "Resource: !GetAtt Queue1.Arn",
        ),
        (
            "e7",
            "invoke",
            "bedrock:InvokeModel",
            "foundation-model/amazon.nova-lite-v1:0",
        ),
    ];
    for (edge, verb, action, resource) in expect {
        let p = out.permissions.iter().find(|p| p.edge == edge).unwrap();
        assert_eq!(p.who, "stepfunctions-1");
        assert_eq!(p.verbs, [verb]);
        assert_eq!(p.actions, [action]);
        let policy = block(&out, &p.resource).join("\n");
        assert!(policy.contains("- !Ref StateMachine1Role"));
        assert!(policy.contains(resource), "{edge}");
        // ステートマシンは、ポリシーができてから作る
        let machine = block(&out, "StateMachine1").join("\n");
        assert!(machine.contains(&format!("      - {}", p.resource)));
    }
    assert!(!out.code.contains("Resource: \"*\""));
}

#[test]
fn 読むだけの線は_読むステップと読む権限だけになる() {
    let out = generate(&load("stepfunctions_flow"));
    let machine = block(&out, "StateMachine2").join("\n");
    assert!(machine.contains("states:::dynamodb:getItem"));
    assert!(!machine.contains("putItem"));
    let p = out.permissions.iter().find(|p| p.edge == "e10").unwrap();
    assert_eq!(p.verbs, ["read"]);
    assert_eq!(p.actions, ["dynamodb:GetItem"]);
    // 書くほうは、テーブルのキーの名前に合わせる
    let write = block(&out, "StateMachine1").join("\n");
    assert!(write.contains("orderId:\n                  \"S.$\": \"$$.Execution.Name\""));
}

#[test]
fn fifoのキューには_グループと重複を見分けるidを付けて送る() {
    let out = generate(&load("stepfunctions_flow"));
    let machine = block(&out, "StateMachine1").join("\n");
    assert_eq!(machine.matches("\"MessageGroupId.$\"").count(), 1);
    assert_eq!(machine.matches("\"MessageDeduplicationId.$\"").count(), 1);
    assert_eq!(machine.matches("\"MessageBody.$\"").count(), 2);
}

#[test]
fn 処理の部品からは_実行を始める権限と_arnの環境変数になる() {
    let out = generate(&load("stepfunctions_flow"));
    let p = out.permissions.iter().find(|p| p.edge == "e9").unwrap();
    assert_eq!(p.who, "lambda-2");
    assert_eq!(p.verbs, ["invoke"]);
    // 高速は、結果を待つ呼び方も許す
    assert_eq!(
        p.actions,
        ["states:StartExecution", "states:StartSyncExecution"]
    );
    assert!(
        block(&out, &p.resource)
            .join("\n")
            .contains("Resource: !Ref StateMachine2")
    );
    assert!(out.code.contains("STATE_MACHINE_ARN: !Ref StateMachine2"));
    // 標準は、始めるだけ
    let p = out.permissions.iter().find(|p| p.edge == "e1").unwrap();
    assert_eq!(p.actions, ["states:StartExecution"]);
}

#[test]
fn 呼びあう関数とステートマシンは_待ちあいにしない() {
    let g = load("stepfunctions_flow");
    assert_eq!(build::cycle(&build::build(&g).resources), None);
    let out = generate(&g);
    // 受付 → 注文の流れ → 受付。受付に ARN の環境変数を足すと、お互いを待ちあう
    assert!(!out.code.contains("STATE_MACHINE_ARN: !Ref StateMachine1"));
    assert!(
        out.notices.iter().any(|n| n.kind == "adjusted"
            && n.ids == ["e1"]
            && n.text.contains("STATE_MACHINE_ARN"))
    );
    // 権限は残る
    assert!(out.code.contains("Function1ToStateMachine1Policy:"));
}

#[test]
fn モデルが空の相手は_ステップにせず_お知らせに出す() {
    let out = generate(&load("stepfunctions_flow"));
    let machine = block(&out, "StateMachine2").join("\n");
    assert!(!machine.contains("Model2"));
    assert!(!machine.contains("bedrockruntime"));
    assert!(out.permissions.iter().all(|p| p.edge != "e11"));
    assert!(
        out.notices
            .iter()
            .any(|n| n.kind == "pending" && n.ids == ["bedrock-2", "e11"])
    );
}

#[test]
fn ステップの行には_もとの線の印が付く() {
    let out = generate(&load("stepfunctions_flow"));
    let lines: Vec<&str> = out.code.lines().collect();
    let mark = out.marks.iter().find(|m| m.owner == "e5").unwrap();
    assert_eq!(lines[mark.start].trim(), "Queue1:");
    assert!(
        lines[mark.start..mark.end]
            .iter()
            .any(|l| l.contains("sqs:sendMessage"))
    );
    assert!(lines[mark.end - 1].contains("Next: Queue2"));
}

#[test]
fn 英語を選ぶと_お知らせが英語になり_リソースは変わらない() {
    let mut g = load("stepfunctions_flow");
    g.lang = "en".into();
    let en = generate(&g);
    let ja = generate(&load("stepfunctions_flow"));
    assert!(
        en.notices
            .iter()
            .any(|n| n.text.contains("in the order the lines were drawn"))
    );
    assert!(en.code.contains("# Execution role for 注文の流れ"));
    assert_eq!(en.blocks.len(), ja.blocks.len());
    assert_eq!(en.notices.len(), ja.notices.len());
    assert_eq!(en.code.lines().count(), ja.code.lines().count());
}
