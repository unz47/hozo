use engine::generate;
use engine::model::Graph;

fn load(name: &str) -> Graph {
    let path = format!("{}/tests/graphs/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// 論理 ID `id` のリソースの行。
fn block(out: &engine::model::Output, id: &str) -> String {
    let b = out.blocks.iter().find(|b| b.id == id).unwrap();
    out.code.lines().collect::<Vec<_>>()[b.start..b.end].join("\n")
}

#[test]
fn モデルだけを置いても_リソースもお知らせも出ない() {
    let out = generate(&load("bedrock_alone"));
    assert!(out.code.is_empty());
    assert!(out.notices.is_empty());
}

#[test]
fn モデルのリソースは出ず_線が権限と環境変数を足す() {
    let out = generate(&load("bedrock_models"));
    assert!(out.blocks.iter().all(|b| !b.id.starts_with("Model")));
    let p = out.permissions.iter().find(|p| p.edge == "e1").unwrap();
    assert_eq!(p.who, "lambda-1");
    assert_eq!(p.what, "bedrock-1");
    assert_eq!(p.verbs, ["invoke"]);
    assert_eq!(
        p.actions,
        [
            "bedrock:InvokeModel",
            "bedrock:InvokeModelWithResponseStream"
        ]
    );
    let policy = block(&out, "Function1ToModel1Policy");
    assert!(policy.contains("- !Ref Function1Role"));
    assert!(policy.contains(
        "Resource: !Sub \"arn:${AWS::Partition}:bedrock:${AWS::Region}::foundation-model/amazon.nova-lite-v1:0\""
    ));
    // 同じ種類の相手が複数あるので、環境変数に相手の ID が付く
    assert!(
        out.code
            .contains("BEDROCK_MODEL_ID_MODEL1: amazon.nova-lite-v1:0")
    );
    assert!(!out.code.contains("Resource: \"*\""));
}

#[test]
fn 推論プロファイルは_プロファイルと_その先のモデルの両方を許す() {
    let out = generate(&load("bedrock_models"));
    let policy = block(&out, "Function1ToModel2Policy");
    assert!(policy.contains(
        "- !Sub \"arn:${AWS::Partition}:bedrock:${AWS::Region}:${AWS::AccountId}:inference-profile/us.amazon.nova-lite-v1:0\""
    ));
    assert!(policy.contains(
        "- !Sub \"arn:${AWS::Partition}:bedrock:*::foundation-model/amazon.nova-lite-v1:0\""
    ));
    // 前後の空白は取る
    assert!(
        out.code
            .contains("BEDROCK_MODEL_ID_MODEL2: us.amazon.nova-lite-v1:0")
    );
}

#[test]
fn arnを入れたら_そのまま権限の相手にする() {
    let out = generate(&load("bedrock_models"));
    let policy = block(&out, "Function1ToModel3Policy");
    assert!(policy.contains(
        "Resource: arn:aws:bedrock:us-east-1:111122223333:application-inference-profile/abcdefghijkl"
    ));
}

#[test]
fn モデルが空か_使えない文字のときは_権限を出さずにお知らせに出す() {
    let out = generate(&load("bedrock_models"));
    assert!(!out.code.contains("Function1ToModel4Policy"));
    assert!(!out.code.contains("Function1ToModel5Policy"));
    assert!(!out.code.contains("AWS::AccountId} nova"));
    assert_eq!(out.permissions.len(), 3);
    let pending: Vec<_> = out.notices.iter().filter(|n| n.kind == "pending").collect();
    assert_eq!(pending.len(), 2);
    assert_eq!(pending[0].ids, ["bedrock-4", "e4"]);
    assert!(pending[0].text.contains("モデル ID を入れると出ます"));
    assert_eq!(pending[1].ids, ["bedrock-5", "e5"]);
    assert!(pending[1].text.contains("使えない文字"));
    // 線のないモデル（bedrock-6）は、何も言わない
    assert!(
        out.notices
            .iter()
            .all(|n| !n.ids.contains(&"bedrock-6".to_string()))
    );
}

#[test]
fn 英語を選ぶと_お知らせが英語になる() {
    let mut g = load("bedrock_models");
    g.lang = "en".into();
    let out = generate(&g);
    assert!(
        out.notices
            .iter()
            .any(|n| n.kind == "pending" && n.text.contains("Fill in its \"Model\" field"))
    );
}
