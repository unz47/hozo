//! Bedrock（生成 AI）。リソースは出さない。線が、モデルを呼ぶ権限を足す。
//!
//! モデルが決まっていないあいだは、線は出ない（`emits`）。

use super::Part;
use crate::ir::{Val, s, sub};
use crate::model::Node;
use crate::wire::{Ctx, Out, Wire, statement};

pub struct Def;

/// 項目「モデル」から読んだもの。
pub struct Model {
    /// 呼ぶときに渡す ID（入力のまま）。
    pub id: String,
    /// 権限の `Resource`。
    pub resource: Val,
}

/// 複数のリージョンにまたがる推論プロファイルの ID に付く、地域の接頭辞。
const GEO: [&str; 8] = ["us", "eu", "apac", "jp", "au", "ca", "global", "us-gov"];

/// 項目「モデル」を読む。空か、ID に使えない文字があれば `None`（推測で埋めない）。
pub fn model_of(n: &Node) -> Option<Model> {
    let id = n.text("model").map(str::trim).unwrap_or("");
    // `!Sub` の中に入れるので、`${` などが混ざらないようにする
    let ok = |c: char| c.is_ascii_alphanumeric() || ".:_/-".contains(c);
    if id.is_empty() || !id.chars().all(ok) {
        return None;
    }
    let resource = if id.starts_with("arn:") {
        s(id)
    } else if let Some((geo, model)) = id.split_once('.')
        && GEO.contains(&geo)
    {
        // 推論プロファイルは、プロファイルそのものと、その先の各リージョンのモデルの両方に許可が要る
        Val::List(vec![
            sub(&format!(
                "arn:${{AWS::Partition}}:bedrock:${{AWS::Region}}:${{AWS::AccountId}}:inference-profile/{id}"
            )),
            sub(&format!(
                "arn:${{AWS::Partition}}:bedrock:*::foundation-model/{model}"
            )),
        ])
    } else {
        sub(&format!(
            "arn:${{AWS::Partition}}:bedrock:${{AWS::Region}}::foundation-model/{id}"
        ))
    };
    Some(Model {
        id: id.to_string(),
        resource,
    })
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Model")
    }

    /// リソースはないので、「線が権限を足せるか（モデルが決まっているか）」を返す。
    fn emits(&self, _cx: &Ctx, n: &Node) -> bool {
        model_of(n).is_some()
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        // 線があるのにモデルが決まっていないときだけ、知らせる
        let waiting = cx.lines_into(n);
        if waiting.is_empty() || model_of(n).is_some() {
            return;
        }
        let title = cx.title(&n.id);
        let empty = n.text("model").is_none_or(|m| m.trim().is_empty());
        let text = match (cx.en, empty) {
            (true, true) => format!(
                "The permission to call \"{title}\" is not in the code yet. Fill in its \"Model\" field with a model ID and it will appear."
            ),
            (true, false) => format!(
                "The permission to call \"{title}\" is not in the code yet. Its \"Model\" field has characters a model ID cannot contain. Use a model ID, an inference profile ID, or an ARN."
            ),
            (false, true) => format!(
                "「{title}」を呼ぶ権限は、まだコードに出ません。項目「モデル」にモデル ID を入れると出ます。"
            ),
            (false, false) => format!(
                "「{title}」を呼ぶ権限は、まだコードに出ません。項目「モデル」に、モデル ID に使えない文字があります。モデル ID、推論プロファイルの ID、ARN のどれかを入れてください。"
            ),
        };
        let mut ids = vec![n.id.clone()];
        ids.extend(waiting.iter().map(|e| e.id.clone()));
        out.notice("pending", text, ids);
    }

    /// 処理の部品 → モデル：呼ぶ権限と、モデルの ID。
    fn incoming(&self, _cx: &Ctx, w: &Wire, out: &mut Out) {
        // モデルが決まっていないときは出さない（お知らせは `emit` が出す）
        let Some(model) = model_of(w.dst) else {
            return;
        };
        let actions = [
            "bedrock:InvokeModel",
            "bedrock:InvokeModelWithResponseStream",
        ];
        let st = statement(&actions, model.resource);
        w.policy(out, w.src, vec!["invoke"], vec![st]);
        w.env(out, "BEDROCK_MODEL_ID", s(&model.id));
    }
}
