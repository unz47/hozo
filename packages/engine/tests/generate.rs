use engine::model::Graph;
use engine::{build, generate};

fn load(name: &str) -> Graph {
    let path = format!("{}/tests/graphs/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn 関数からテーブルへの線は_ポリシーと環境変数になる() {
    let out = generate(&load("small"));
    assert!(out.code.contains("Function1ToTable1Policy:"));
    assert!(out.code.contains("TABLE_NAME: !Ref Table1"));
    assert!(out.code.contains("dynamodb:PutItem"));
    assert_eq!(out.permissions.len(), 1);
    assert_eq!(out.permissions[0].verbs, ["read", "write"]);
    // 環境変数の行は、線から来たものとして印が付く
    let mark = out
        .marks
        .iter()
        .find(|m| m.owner == "lambda-1>dynamodb-1")
        .unwrap();
    let lines: Vec<&str> = out.code.lines().collect();
    assert!(lines[mark.start].contains("TABLE_NAME"));
    assert_eq!(mark.end, mark.start + 1);
}

#[test]
fn かたまりの行番号は_そのリソースを指す() {
    let out = generate(&load("all"));
    let lines: Vec<&str> = out.code.lines().collect();
    for b in &out.blocks {
        assert!(
            lines[b.start..b.end]
                .iter()
                .any(|l| *l == format!("  {}:", b.id)),
            "{}",
            b.id
        );
        assert!(
            lines[b.start..b.end].iter().all(|l| !l.is_empty()),
            "{}",
            b.id
        );
    }
}

#[test]
fn 待ちあいになる環境変数は外す() {
    let g = load("all");
    let built = build::build(&g);
    assert_eq!(build::cycle(&built.resources), None);
    let out = generate(&g);
    // バケット → 注文 → バケット、注文 ⇄ 集計
    assert!(!out.code.contains("BUCKET_NAME"));
    assert!(out.notices.iter().any(|n| n.text.contains("BUCKET_NAME")));
    assert_eq!(out.code.matches("FUNCTION_NAME:").count(), 1);
}

#[test]
fn 読むだけの線は_書く権限を出さない() {
    let out = generate(&load("all"));
    let p = out.permissions.iter().find(|p| p.edge == "e2").unwrap();
    assert_eq!(p.verbs, ["read"]);
    assert!(
        p.actions
            .iter()
            .all(|a| !a.contains("Put") && !a.contains("Delete"))
    );
    // 同じ種類の相手が 2 つあるので、環境変数に相手の ID が付く
    assert!(out.code.contains("TABLE_NAME_TABLE1: !Ref Table1"));
    assert!(out.code.contains("TABLE_NAME_TABLE2: !Ref Table2"));
}

#[test]
fn キューの可視性を_受け取る関数のタイムアウトに合わせる() {
    let out = generate(&load("all"));
    assert!(out.code.contains("VisibilityTimeout: 60"));
    assert!(
        out.notices
            .iter()
            .any(|n| n.kind == "adjusted" && n.text.contains("60 秒"))
    );
}

#[test]
fn コードにならないものは_お知らせに出すか_黙って飛ばす() {
    // まだ対応していない部品は、名前をまとめてお知らせに出す
    let mut g = load("all");
    g.nodes[0].kind = "rds".into();
    let out = generate(&g);
    assert!(
        out.notices
            .iter()
            .any(|n| n.kind == "pending" && n.ids == ["vpc-1"])
    );
    assert!(
        out.notices
            .iter()
            .all(|n| !n.ids.contains(&"user-1".to_string()))
    );
    assert!(generate(&Graph::default()).code.is_empty());
}

#[test]
fn 英語を選ぶと_区切りとコメントとお知らせが英語になる() {
    let mut graph = load("all");
    graph.lang = "en".into();
    let out = generate(&graph);
    assert!(out.code.contains("# ── Parts ──"));
    assert!(out.code.contains("# ── Permissions ──"));
    assert!(out.code.contains("Execution role for"));
    assert!(!out.code.contains("の実行ロール"));
    assert!(
        out.notices
            .iter()
            .any(|n| n.kind == "adjusted" && n.text.starts_with("Raised the visibility timeout"))
    );
    // 言葉を変えても、リソースの中身は変わらない
    let ja = generate(&load("all"));
    assert_eq!(out.blocks.len(), ja.blocks.len());
    assert_eq!(out.code.lines().count(), ja.code.lines().count());
}
