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

#[test]
fn 置いただけで_ユーザープールとアプリクライアントが出る() {
    let out = generate(&load("apigw_alone"));
    let pool = block(&out, "UserPool1");
    assert!(pool.contains("Type: AWS::Cognito::UserPool"));
    assert!(pool.contains("UsernameAttributes:\n        - email"));
    assert!(pool.contains("AutoVerifiedAttributes:\n        - email"));
    assert!(pool.contains("MfaConfiguration: \"OFF\""));
    let client = block(&out, "UserPool1Client");
    assert!(client.contains("UserPoolId: !Ref UserPool1"));
    assert!(client.contains("GenerateSecret: false"));
}

#[test]
fn だれでも登録できることを_お知らせに出す() {
    let out = generate(&load("apigw_alone"));
    let n = out
        .notices
        .iter()
        .find(|n| n.text.contains("だれでも自分で登録"));
    assert_eq!(n.unwrap().ids, ["cognito-1"]);
    assert!(n.unwrap().text.contains("AllowAdminCreateUserOnly"));
}

#[test]
fn ユーザー名でのサインインと多要素認証を選べる() {
    let out = generate(&load("cognito_lambda"));
    let pool = block(&out, "UserPool1");
    assert!(!pool.contains("UsernameAttributes"));
    assert!(pool.contains("MfaConfiguration: \"ON\""));
    assert!(pool.contains("EnabledMfas:\n        - SOFTWARE_TOKEN_MFA"));
}

#[test]
fn 関数への線は_トリガーと呼び出しの許可になる() {
    let out = generate(&load("cognito_lambda"));
    let pool = block(&out, "UserPool1");
    assert!(pool.contains("LambdaConfig:\n        PostConfirmation: !GetAtt Function1.Arn"));
    // 許可は、このユーザープールからの呼び出しに絞る
    let permission = block(&out, "UserPool1ToFunction1Permission");
    assert!(permission.contains("Principal: cognito-idp.amazonaws.com"));
    assert!(permission.contains("SourceArn: !GetAtt UserPool1.Arn"));
    assert_eq!(out.permissions.len(), 1);
    let p = &out.permissions[0];
    assert_eq!(
        (p.edge.as_str(), p.who.as_str(), p.what.as_str()),
        ("e1", "cognito-1", "lambda-1")
    );
    assert_eq!(p.verbs, ["invoke"]);
    // トリガーの行は、線から来たものとして印が付く
    let mark = out.marks.iter().find(|m| m.owner == "e1").unwrap();
    assert!(
        out.code
            .lines()
            .nth(mark.start)
            .unwrap()
            .contains("PostConfirmation")
    );
    assert!(
        out.notices
            .iter()
            .any(|n| n.kind == "adjusted" && n.ids == ["e1"])
    );
}

#[test]
fn 関数への線が_2_本あるときは_1_本めだけを使い_残りを知らせる() {
    let out = generate(&load("cognito_lambda"));
    assert!(!out.code.contains("UserPool1ToFunction2Permission"));
    assert!(!block(&out, "UserPool1").contains("Function2"));
    let n = out.notices.iter().find(|n| n.kind == "pending").unwrap();
    assert_eq!(n.ids, ["e2"]);
}

#[test]
fn 待ちあいを作らない() {
    let built = build::build(&load("cognito_lambda"));
    assert_eq!(build::cycle(&built.resources), None);
}

#[test]
fn 英語を選ぶと_お知らせが英語になる() {
    let mut graph = load("cognito_lambda");
    graph.lang = "en".into();
    let out = generate(&graph);
    assert!(
        out.notices
            .iter()
            .any(|n| n.text.starts_with("Anyone can sign up"))
    );
    assert!(
        out.notices
            .iter()
            .any(|n| n.text.contains("PostConfirmation"))
    );
    assert!(out.code.contains("# App client of Cognito"));
}
