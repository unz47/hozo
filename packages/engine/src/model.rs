//! 画面とやりとりするデータ。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ir::Group;

#[derive(Deserialize, Debug, Default)]
pub struct Graph {
    /// コメントとお知らせの言葉（"en" なら英語、それ以外は日本語）。
    #[serde(default)]
    pub lang: String,
    /// 見積もりの地域（なければ ap-northeast-1）。
    #[serde(default)]
    pub region: String,
    /// 見積もりの、使われ方の想定（small・medium・large。なければ medium）。
    #[serde(default)]
    pub level: String,
    /// 書き出す形式：`cfn`（CloudFormation の YAML）・`cdk`（TypeScript）・`terraform`（HCL）。なければ `cfn`。
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub edges: Vec<Edge>,
}

#[derive(Deserialize, Debug)]
pub struct Node {
    pub id: String,
    pub kind: String,
    /// 入っている箱。
    #[serde(default)]
    pub parent: Option<String>,
    /// 画面での呼び名（付けた名前、なければ部品の種類）。
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub props: BTreeMap<String, serde_json::Value>,
}

impl Node {
    pub fn text(&self, key: &str) -> Option<&str> {
        self.props.get(key).and_then(|v| v.as_str())
    }
    pub fn flag(&self, key: &str, default: bool) -> bool {
        self.props
            .get(key)
            .and_then(|v| v.as_bool())
            .unwrap_or(default)
    }
    /// 数の欄。読めない値は初期値にし、範囲の外は端に寄せる。
    pub fn number(&self, key: &str, default: i64, min: i64, max: i64) -> i64 {
        let v = self.props.get(key);
        let n = v
            .and_then(|v| v.as_i64())
            .or_else(|| {
                v.and_then(|v| v.as_str())
                    .and_then(|t| t.trim().parse().ok())
            })
            .unwrap_or(default);
        n.clamp(min, max)
    }
}

#[derive(Deserialize, Debug)]
pub struct Edge {
    pub id: String,
    pub source: String,
    pub target: String,
    /// 何をするか：`read`・`write`・`both`。指定がなければ `both`。
    #[serde(default)]
    pub access: Option<String>,
}

#[derive(Serialize, Debug, Default)]
pub struct Output {
    /// 選んだ形式（`Graph::format`）のコード。出すものがなければ空。
    pub code: String,
    /// リソースごとのかたまり。`start`・`end` は `code` の行番号（0 始まり、`end` は含まない）。
    pub blocks: Vec<Block>,
    /// 種類（部品・権限・配線）ごとの区切り。`start` は見出しのコメント行。
    pub sections: Vec<Section>,
    /// かたまりの中で、別の線から来た部分（環境変数、通知設定など）。
    pub marks: Vec<Mark>,
    pub permissions: Vec<Permission>,
    pub notices: Vec<Notice>,
    /// 危険箇所（`rules.rs`）。危険が先。
    pub findings: Vec<crate::rules::Finding>,
    /// 月額のおおよその見積もり（`cost.rs`）。
    pub estimate: crate::cost::Estimate,
    /// リソースの一覧（形式によらない）。詳細設計で、部品の付随するリソースを選ぶのに使う。
    pub resources: Vec<ResourceInfo>,
}

#[derive(Serialize, Debug)]
pub struct ResourceInfo {
    pub id: String,
    #[serde(rename = "type")]
    pub typ: &'static str,
    pub owners: Vec<String>,
}

#[derive(Serialize, Debug)]
pub struct Block {
    pub id: String,
    #[serde(rename = "type")]
    pub typ: String,
    pub group: Group,
    pub owners: Vec<String>,
    pub title: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Serialize, Debug)]
pub struct Section {
    pub group: Group,
    pub start: usize,
    pub end: usize,
    /// 入っているリソースの数。
    pub count: usize,
}

#[derive(Serialize, Debug)]
pub struct Mark {
    pub owner: String,
    pub start: usize,
    pub end: usize,
}

/// 「誰が・何に・何をできるか」。
#[derive(Serialize, Debug)]
pub struct Permission {
    /// もとになった線。
    pub edge: String,
    /// 権限をもらう部品。
    pub who: String,
    /// 相手の部品。
    pub what: String,
    /// できること：`read`・`write`・`send`・`receive`・`invoke`・`stream`。
    pub verbs: Vec<&'static str>,
    /// 実際に許可するアクション。
    pub actions: Vec<String>,
    /// この権限を書いているリソース。
    pub resource: String,
}

#[derive(Serialize, Debug)]
pub struct Notice {
    /// `adjusted`：自動で補った・合わせたこと。`pending`：まだコードに出ないもの。
    pub kind: &'static str,
    pub text: String,
    /// 関係する部品・線。
    pub ids: Vec<String>,
}
