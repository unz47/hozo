//! 図（部品・線・入れ子）を、コードに変換する。
//!
//! ブラウザ（WASM）と、コマンドライン・CI（ふつうのバイナリ）で同じコードを使う。

pub mod build;
pub mod cdk;
pub mod cfn;
pub mod cost;
pub mod ir;
pub mod layout;
pub mod model;
pub mod network;
pub mod overrides;
pub mod parts;
pub mod rules;
pub mod shape;
pub mod tf;
pub mod tf_aws;
pub mod wire;

use model::{Graph, Output};

pub fn generate(graph: &Graph) -> Output {
    let built = build::build(graph);
    let en = graph.lang == "en";
    let emitted = match graph.format.as_str() {
        "cdk" => cdk::emit(&built.params, &built.resources, en),
        "terraform" => tf::emit(&built.params, &built.resources, en, &graph.region),
        _ => cfn::emit(&built.params, &built.resources, en),
    };
    Output {
        code: emitted.lines.join("\n"),
        blocks: emitted.blocks,
        sections: emitted.sections,
        marks: emitted.marks,
        permissions: built.permissions,
        notices: built.notices,
        findings: {
            let mut found = rules::check(graph);
            rules::check_resources(graph, &built.resources, &mut found);
            found
        },
        estimate: cost::estimate(graph),
        resources: built
            .resources
            .iter()
            .map(|r| model::ResourceInfo {
                id: r.id.clone(),
                typ: r.typ,
                owners: r.owners.clone(),
            })
            .collect(),
    }
}

/// JSON で受け取り、JSON で返す。読めない入力には、空の結果を返す。
pub fn generate_json(input: &str) -> String {
    let graph: Graph = serde_json::from_str(input).unwrap_or_default();
    serde_json::to_string(&generate(&graph)).unwrap_or_else(|_| "{}".into())
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    pub fn generate(input: &str) -> String {
        super::generate_json(input)
    }

    #[wasm_bindgen]
    pub fn layout(input: &str) -> String {
        super::layout::layout_json(input)
    }
}
