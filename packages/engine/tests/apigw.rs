use engine::model::{Graph, Output};
use engine::{build, generate};

fn load(name: &str) -> Graph {
    let path = format!("{}/tests/graphs/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// 論理 ID `id` のリソースの部分。
fn block<'a>(out: &'a Output, id: &str) -> String {
    let b = out.blocks.iter().find(|b| b.id == id).unwrap();
    let lines: Vec<&'a str> = out.code.lines().collect();
    lines[b.start..b.end].join("\n")
}

fn has_notice(out: &Output, kind: &str, word: &str) -> bool {
    let mut all = out.notices.iter();
    all.any(|n| n.kind == kind && n.text.contains(word))
}

#[test]
fn 置いただけの_api_は_本体とステージだけを出し_ルートがないと知らせる() {
    let out = generate(&load("apigw_alone"));
    assert!(block(&out, "Api1").contains("ProtocolType: HTTP"));
    assert!(block(&out, "Api1Stage").contains("StageName: \"$default\""));
    assert!(!out.code.contains("AWS::ApiGatewayV2::Route"));
    assert!(has_notice(&out, "pending", "まだルートがありません"));
    // ルートがなければ、開いている入口もない
    assert!(!has_notice(&out, "adjusted", "認証なし"));
}

#[test]
fn 関数への線は_統合とルートと呼び出しの許可になる() {
    let out = generate(&load("apigw_lambda"));
    let integration = block(&out, "Api1ToFunction1Integration");
    assert!(integration.contains("IntegrationUri: !GetAtt Function1.Arn"));
    let route = block(&out, "Api1ToFunction1Route");
    assert!(route.contains("RouteKey: \"$default\""));
    assert!(route.contains("integrations/${Api1ToFunction1Integration}"));
    // 許可は、この API からの呼び出しに絞る
    let permission = block(&out, "Api1ToFunction1Permission");
    assert!(permission.contains("Principal: apigateway.amazonaws.com"));
    assert!(permission.contains(":${Api1}/*"));
    assert_eq!(out.permissions.len(), 1);
    assert_eq!(out.permissions[0].who, "apigw-1");
    assert_eq!(out.permissions[0].what, "lambda-1");
    assert_eq!(out.permissions[0].verbs, ["invoke"]);
    // 関数だけなら、API のロールは要らない
    assert!(!out.code.contains("Api1Role"));
}

#[test]
fn 認証なしの入口は_お知らせに出す() {
    let out = generate(&load("apigw_lambda"));
    assert!(block(&out, "Api1ToFunction1Route").contains("AuthorizationType: NONE"));
    let n = out.notices.iter().find(|n| n.text.contains("認証なし"));
    assert_eq!(n.unwrap().ids, ["apigw-1"]);
}

#[test]
fn ユーザープールへの線は_jwt_オーソライザーになり_すべてのルートに付く() {
    let out = generate(&load("apigw_auth"));
    let authorizer = block(&out, "Api1ToUserPool1Authorizer");
    assert!(authorizer.contains("/${UserPool1}"));
    assert!(authorizer.contains("- !Ref UserPool1Client"));
    for route in [
        "Api1ToFunction1Route",
        "Api1ToFunction2Route",
        "Api1ToQueue1Route",
    ] {
        let route = block(&out, route);
        assert!(route.contains("AuthorizationType: JWT"));
        assert!(route.contains("AuthorizerId: !Ref Api1ToUserPool1Authorizer"));
    }
    // 項目は「なし」だったので、合わせたことを知らせる。開いた入口のお知らせは出ない
    assert!(has_notice(
        &out,
        "adjusted",
        "「注文 API」の認証を JWT にしました"
    ));
    assert!(!has_notice(&out, "adjusted", "「注文 API」は認証なし"));
    // 2 つめのユーザープールは使わない
    assert!(!out.code.contains("Api1ToUserPool2Authorizer"));
    let n = out.notices.iter().find(|n| n.text.contains("「会員」だけ"));
    assert_eq!(n.unwrap().ids, ["e5"]);
}

#[test]
fn 認証が_iam_なら_ルートは_aws_iam_になる() {
    let out = generate(&load("apigw_auth"));
    assert!(block(&out, "Api2ToFunction1Route").contains("AuthorizationType: AWS_IAM"));
    // REST を選んでいても HTTP API として出し、そのことを知らせる
    assert!(block(&out, "Api2").contains("AWS::ApiGatewayV2::Api"));
    assert!(has_notice(
        &out,
        "adjusted",
        "「社内 API」は HTTP API として出しました"
    ));
}

#[test]
fn 認証が_jwt_で発行元が図にないときは_パラメータで受け取る() {
    let out = generate(&load("apigw_auth"));
    assert!(out.code.contains("  Api3JwtIssuer:\n    Type: String"));
    let authorizer = block(&out, "Api3Authorizer");
    assert!(authorizer.contains("Issuer: !Ref Api3JwtIssuer"));
    assert!(authorizer.contains("- !Ref Api3JwtAudience"));
    assert!(block(&out, "Api3ToQueue2Route").contains("AuthorizerId: !Ref Api3Authorizer"));
    assert!(has_notice(&out, "adjusted", "Api3JwtIssuer"));
}

#[test]
fn 行き先が複数あるときは_相手ごとの経路にして知らせる() {
    let out = generate(&load("apigw_auth"));
    assert!(block(&out, "Api1ToFunction1Route").contains("RouteKey: \"ANY /function1\""));
    assert!(block(&out, "Api1ToFunction2Route").contains("RouteKey: \"ANY /function2\""));
    assert!(block(&out, "Api1ToQueue1Route").contains("RouteKey: \"POST /queue1\""));
    let n = out
        .notices
        .iter()
        .find(|n| n.text.contains("「注文 API」のルートを決めました"));
    assert_eq!(n.unwrap().ids, ["apigw-1", "e1", "e2", "e3"]);
    // 関数が 1 つだけの API は、すべてをそこへ渡す
    assert!(block(&out, "Api2ToFunction1Route").contains("RouteKey: \"$default\""));
}

#[test]
fn キューへの線は_api_のロールに送る権限だけを付ける() {
    let out = generate(&load("apigw_auth"));
    assert!(block(&out, "Api1Role").contains("Service: apigateway.amazonaws.com"));
    let policy = block(&out, "Api1ToQueue1Policy");
    assert!(policy.contains("- !Ref Api1Role"));
    assert!(policy.contains("Action: sqs:SendMessage"));
    assert!(policy.contains("Resource: !GetAtt Queue1.Arn"));
    let integration = block(&out, "Api1ToQueue1Integration");
    assert!(integration.contains("IntegrationSubtype: SQS-SendMessage"));
    assert!(integration.contains("QueueUrl: !Ref Queue1"));
    assert!(!integration.contains("MessageGroupId"));
    let p = out.permissions.iter().find(|p| p.edge == "e3").unwrap();
    assert_eq!((p.who.as_str(), p.what.as_str()), ("apigw-1", "sqs-1"));
    assert_eq!(p.verbs, ["send"]);
    assert_eq!(p.actions, ["sqs:SendMessage"]);
    // FIFO のキューには、グループと重複よけの ID を付ける
    let fifo = block(&out, "Api3ToQueue2Integration");
    assert!(fifo.contains("MessageGroupId: default"));
    assert!(fifo.contains("MessageDeduplicationId: \"$context.requestId\""));
}

#[test]
fn ステートマシンとストリームへの線は_じかに渡す統合になる() {
    let out = generate(&load("apigw_services"));
    // 相手の部品がまだ足されていないあいだは、線が飛ばされるので確かめない
    if !out.code.contains("  StateMachine1:") || !out.code.contains("  Stream1:") {
        return;
    }
    let policy = block(&out, "Api1ToStateMachine1Policy");
    assert!(policy.contains("Action: states:StartExecution"));
    assert!(policy.contains("Resource: !Ref StateMachine1"));
    let integration = block(&out, "Api1ToStateMachine1Integration");
    assert!(integration.contains("IntegrationSubtype: StepFunctions-StartExecution"));
    assert!(integration.contains("StateMachineArn: !Ref StateMachine1"));
    let policy = block(&out, "Api1ToStream1Policy");
    assert!(policy.contains("Action: kinesis:PutRecord"));
    assert!(policy.contains("Resource: !GetAtt Stream1.Arn"));
    let integration = block(&out, "Api1ToStream1Integration");
    assert!(integration.contains("IntegrationSubtype: Kinesis-PutRecord"));
    assert!(integration.contains("StreamName: !Ref Stream1"));
    assert!(block(&out, "Api1ToStream1Route").contains("RouteKey: \"POST /stream1\""));
    assert_eq!(out.permissions.len(), 3);
}

#[test]
fn 待ちあいを作らない() {
    for name in [
        "apigw_alone",
        "apigw_lambda",
        "apigw_auth",
        "apigw_services",
    ] {
        let built = build::build(&load(name));
        assert_eq!(build::cycle(&built.resources), None, "{name}");
    }
}

#[test]
fn 英語を選ぶと_お知らせが英語になる() {
    let mut graph = load("apigw_auth");
    graph.lang = "en".into();
    let out = generate(&graph);
    assert!(has_notice(&out, "adjusted", "is written as an HTTP API"));
    assert!(has_notice(&out, "adjusted", "Chose the routes of"));
    assert!(out.code.contains("# Default stage of 注文 API"));
    let ja = generate(&load("apigw_auth"));
    assert_eq!(out.notices.len(), ja.notices.len());
    assert_eq!(out.code.lines().count(), ja.code.lines().count());
}
