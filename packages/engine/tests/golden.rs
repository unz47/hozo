//! 出力が変わっていないことを、控え（`tests/golden/`）と比べて確かめる。
//!
//! 出力を意図して変えたときは、`UPDATE_GOLDEN=1 cargo test --test golden` で控えを作り直す。

use engine::generate_json;

fn dir() -> String {
    format!("{}/tests", env!("CARGO_MANIFEST_DIR"))
}

fn check(file: &str, actual: &str) {
    let path = format!("{}/golden/{file}", dir());
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap();
    assert!(expected == actual, "{file} が控えと違います");
}

fn compare(name: &str) {
    let text = std::fs::read_to_string(format!("{}/graphs/{name}.json", dir())).unwrap();
    // `emit` コマンドの出力と同じ形（テンプレートと、最後の改行）
    let graph: engine::model::Graph = serde_json::from_str(&text).unwrap();
    check(
        &format!("{name}.yaml"),
        &format!("{}\n", engine::generate(&graph).code),
    );
    for (format, ext) in [("cdk", "ts"), ("terraform", "tf")] {
        let mut input: serde_json::Value = serde_json::from_str(&text).unwrap();
        input["format"] = format.into();
        let graph: engine::model::Graph = serde_json::from_value(input).unwrap();
        check(
            &format!("{name}.{ext}"),
            &format!("{}\n", engine::generate(&graph).code),
        );
    }
    for lang in ["ja", "en"] {
        let mut input: serde_json::Value = serde_json::from_str(&text).unwrap();
        input["lang"] = lang.into();
        // 見積もりは単価表（data/prices.json）が新しくなるたびに変わるので、控えには入れない
        let mut out: serde_json::Value =
            serde_json::from_str(&generate_json(&input.to_string())).unwrap();
        out.as_object_mut().unwrap().remove("estimate");
        check(&format!("{name}.{lang}.json"), &out.to_string());
    }
}

#[test]
fn 部品をひととおり置いた図の出力は_控えと同じ() {
    compare("all");
}

#[test]
fn 小さい図の出力は_控えと同じ() {
    compare("small");
}
