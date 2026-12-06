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
fn 値はテンプレートに書かず_自動で生成して_お知らせに出す() {
    let out = generate(&load("secrets_alone"));
    let secret = block(&out.code, "Secret1");
    assert!(secret.contains("Type: AWS::SecretsManager::Secret"));
    assert!(secret.contains("GenerateSecretString:"));
    assert!(!out.code.contains(" SecretString:"));
    let n = out.notices.iter().find(|n| n.ids == ["secrets-1"]).unwrap();
    assert_eq!(n.kind, "adjusted");
    assert!(n.text.contains("自動で生成"));
}

#[test]
fn 自動で更新は_コードに出さずに_お知らせに出す() {
    let out = generate(&load("secrets_alone"));
    assert!(!out.code.contains("RotationSchedule"));
    let pending: Vec<_> = out.notices.iter().filter(|n| n.kind == "pending").collect();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].ids, ["secrets-2"]);
    assert!(pending[0].text.contains("自動で更新"));
}

#[test]
fn 処理の部品からの線は_読む権限と環境変数になる() {
    let out = generate(&load("secrets_wired"));
    let policy = block(&out.code, "Function1ToSecret1Policy");
    assert!(policy.contains("secretsmanager:GetSecretValue"));
    assert!(policy.contains("Resource: !Ref Secret1"));
    assert!(!policy.contains("\"*\""));
    let p = out.permissions.iter().find(|p| p.edge == "e1").unwrap();
    assert_eq!(p.verbs, ["read"]);
    assert!(
        p.actions
            .iter()
            .all(|a| !a.contains("Put") && !a.contains("Update"))
    );
    // 同じ種類の相手が 2 つあるので、環境変数に相手の ID が付く
    let f = block(&out.code, "Function1");
    assert!(f.contains("SECRET_ARN_SECRET1: !Ref Secret1"));
    assert!(f.contains("SECRET_ARN_SECRET2: !Ref Secret2"));
}

#[test]
fn 書くだけの線は_値を読む権限を出さない() {
    let g = load("secrets_wired");
    let out = generate(&g);
    let p = out.permissions.iter().find(|p| p.edge == "e3").unwrap();
    assert_eq!(p.verbs, ["write"]);
    assert_eq!(
        p.actions,
        [
            "secretsmanager:PutSecretValue",
            "secretsmanager:UpdateSecret"
        ]
    );
    assert!(block(&out.code, "Function2").contains("SECRET_ARN: !Ref Secret1"));
    assert_eq!(build::cycle(&build::build(&g).resources), None);
}

#[test]
fn 英語を選ぶと_お知らせが英語になる() {
    let mut g = load("secrets_alone");
    g.lang = "en".into();
    let out = generate(&g);
    assert!(
        out.notices
            .iter()
            .any(|n| n.text.contains("generated at creation"))
    );
    assert!(
        out.notices
            .iter()
            .any(|n| n.kind == "pending" && n.text.contains("rotation"))
    );
    // 図の呼び名が日本語の部品を除けば、英語だけになる
    assert!(
        out.notices
            .iter()
            .filter(|n| n.ids == ["secrets-1"])
            .all(|n| n.text.is_ascii())
    );
}
