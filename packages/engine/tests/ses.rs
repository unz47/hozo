use engine::model::Graph;
use engine::{build, generate};

fn load(name: &str) -> Graph {
    let path = format!("{}/tests/graphs/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// 論理 ID `id` のリソースのかたまり（その行から、次の空行まで）。
fn block(code: &str, id: &str) -> String {
    let lines: Vec<&str> = code.lines().collect();
    let start = lines
        .iter()
        .position(|l| *l == format!("  {id}:"))
        .unwrap_or_else(|| panic!("{id} がない"));
    let rest = &lines[start..];
    let end = rest.iter().position(|l| l.is_empty()).unwrap_or(rest.len());
    rest[..end].join(
        "
",
    )
}

#[test]
fn ドメインが初期値のままなら_パラメータで受け取り_お知らせに出す() {
    let out = generate(&load("ses_alone"));
    assert!(
        out.code
            .contains("Parameters:\n  Identity1Domain:\n    Type: String")
    );
    assert!(block(&out.code, "Identity1").contains("EmailIdentity: !Ref Identity1Domain"));
    assert!(!out.code.contains("example.com"));
    assert!(
        out.notices.iter().any(|n| n.kind == "adjusted"
            && n.ids == ["ses-1"]
            && n.text.contains("Identity1Domain"))
    );
    // 入れてあれば、そのまま使う
    assert!(block(&out.code, "Identity2").contains("EmailIdentity: mail.hozo.test"));
    assert!(!out.code.contains("Identity2Domain"));
}

#[test]
fn ドメインの確認のレコードは_まだ出ないとお知らせに出す() {
    let out = generate(&load("ses_alone"));
    let dkim = out
        .notices
        .iter()
        .filter(|n| n.kind == "pending" && n.text.contains("DKIM"));
    assert_eq!(dkim.count(), 2);
    // 受信の線がなければ、受信ルールは出さない
    assert!(!out.code.contains("AWS::SES::ReceiptRule"));
}

#[test]
fn 処理の部品からの線は_そのドメインから送る権限と環境変数になる() {
    let out = generate(&load("ses_wired"));
    let policy = block(&out.code, "Function1ToIdentity1Policy");
    assert!(policy.contains("ses:SendEmail"));
    assert!(policy.contains(":identity/${Identity1}"));
    assert!(!policy.contains("\"*\""));
    let p = out.permissions.iter().find(|p| p.edge == "e1").unwrap();
    assert_eq!(p.verbs, ["send"]);
    assert!(block(&out.code, "Function1").contains("SES_IDENTITY: !Ref Identity1"));
}

#[test]
fn 受信の線は_1つのルールにまとまり_相手側の許可を待つ() {
    let out = generate(&load("ses_wired"));
    assert!(block(&out.code, "Identity1RuleSet").contains("AWS::SES::ReceiptRuleSet"));
    let rule = block(&out.code, "Identity1Rule");
    assert!(rule.contains("RuleSetName: !Ref Identity1RuleSet"));
    assert!(rule.contains("- mail.hozo.test"));
    assert!(rule.contains("BucketName: !Ref Bucket1"));
    assert!(rule.contains("TopicArn: !Ref Topic1"));
    assert!(rule.contains("FunctionArn: !GetAtt Function2.Arn"));
    for id in [
        "Bucket1Policy",
        "Topic1Policy",
        "Identity1ToFunction2Permission",
    ] {
        assert!(rule.contains(&format!("      - {id}")), "{id}");
    }
    // アクションは、線から来たものとして印が付く
    for e in ["e2", "e3", "e4"] {
        assert!(out.marks.iter().any(|m| m.owner == e), "{e}");
    }
    // ドメインがパラメータのときは、宛先もパラメータになる
    assert!(block(&out.code, "Identity2Rule").contains("- !Ref Identity2Domain"));
}

#[test]
fn 相手側の許可は_sesだけに_自分のアカウントに絞って出す() {
    let out = generate(&load("ses_wired"));
    let bucket = block(&out.code, "Bucket1Policy");
    assert!(bucket.contains("Service: ses.amazonaws.com"));
    assert!(bucket.contains("Action: s3:PutObject"));
    assert!(bucket.contains("Resource: !Sub \"${Bucket1.Arn}/*\""));
    assert!(bucket.contains("\"aws:SourceAccount\": !Ref AWS::AccountId"));
    let func = block(&out.code, "Identity1ToFunction2Permission");
    assert!(func.contains("Principal: ses.amazonaws.com"));
    assert!(func.contains("SourceAccount: !Ref AWS::AccountId"));
    let p = out.permissions.iter().find(|p| p.edge == "e2").unwrap();
    assert_eq!((p.who.as_str(), p.what.as_str()), ("ses-1", "s3-1"));
    assert_eq!(p.actions, ["s3:PutObject"]);
    let p = out.permissions.iter().find(|p| p.edge == "e4").unwrap();
    assert_eq!(p.verbs, ["invoke"]);
}

#[test]
fn 受信には手作業が要ることを_お知らせに出す() {
    let out = generate(&load("ses_wired"));
    let n = out
        .notices
        .iter()
        .find(|n| n.kind == "pending" && n.text.contains("MX"))
        .unwrap();
    assert_eq!(n.ids, ["ses-1", "e2", "e3", "e4"]);
    assert!(n.text.contains("ルールセットを有効"));
    assert!(n.text.contains("リージョン"));
}

#[test]
fn 送信と受信で同じ関数とつないでも_待ちあいにならない() {
    // 受信（lambda-2）は、SES から受け取り、SES へ送る
    let g = load("ses_wired");
    assert_eq!(build::cycle(&build::build(&g).resources), None);
    let out = generate(&g);
    assert!(block(&out.code, "Function2").contains("SES_IDENTITY: !Ref Identity1"));
    assert!(out.notices.iter().all(|n| !n.text.contains("SES_IDENTITY")));
}

#[test]
fn 英語を選ぶと_お知らせが英語になる() {
    let mut g = load("ses_wired");
    g.lang = "en".into();
    let out = generate(&g);
    assert!(out.notices.iter().any(|n| n.text.contains("MX record")));
    assert!(out.code.contains("# Receiving rules for SES"));
    // 図の呼び名（日本語）が入るお知らせ以外は、英語だけになる
    assert!(
        out.notices
            .iter()
            .filter(|n| n.ids.first().is_some_and(|i| i == "ses-1"))
            .all(|n| n.text.is_ascii())
    );
}
