//! 詳細設計：部品の主なリソースに、CloudFormation のプロパティを直接書きこむ。
//!
//! 図の側は、部品の `props.cfn` に `{ "プロパティ名": 値 }` を入れてくる（入力欄は CFN のスキーマから作る）。
//! 部品が出した主なリソース（論理 ID が部品の ID のもの）に、次の決まりで重ねる。
//!
//! - 書かれていないプロパティは、そのまま足す
//! - どちらもオブジェクトなら、中身ごとに重ねる（CloudFront の `DistributionConfig` の一部だけ変える、など）
//! - 図の線や入れ子から決まった値（`!Ref`・`!GetAtt` などを含む値）は変えない。お知らせで知らせる
//! - それ以外の値（メモリの初期値など）は、書いた値で置きかえる
//! - 空の文字列と `null` は「書いていない」とみなす

use crate::ir::{Resource, Val};
use crate::model::Node;
use crate::wire::{Ctx, Out};

/// JSON の値を、中間データの値にする。小数は文字列にする（CloudFormation は数を文字列でも受ける）。
pub fn from_json(v: &serde_json::Value) -> Option<Val> {
    use serde_json::Value as J;
    Some(match v {
        J::Null => return None,
        J::Bool(b) => Val::Bool(*b),
        J::Number(n) => match n.as_i64() {
            Some(i) => Val::Num(i),
            None => Val::Str(n.to_string()),
        },
        J::String(s) if s.trim().is_empty() => return None,
        J::String(s) if s.contains('\n') => Val::Text(s.clone()),
        J::String(s) => Val::Str(s.clone()),
        J::Array(items) => Val::List(items.iter().filter_map(from_json).collect()),
        // 参照の書き方（`{"Ref": …}` など）は、参照として持つ。CDK と Terraform でも、その形式の参照になる
        J::Object(map) if map.len() == 1 && intrinsic(map).is_some() => return intrinsic(map),
        J::Object(map) => Val::Map(
            map.iter()
                .filter_map(|(k, v)| from_json(v).map(|v| (k.clone(), v)))
                .collect(),
        ),
    })
}

/// `{"Ref": "X"}`・`{"Fn::GetAtt": ["X", "Arn"]}`・`{"Fn::Sub": "…"}` を、参照の値にする。
fn intrinsic(map: &serde_json::Map<String, serde_json::Value>) -> Option<Val> {
    use serde_json::Value as J;
    let (k, v) = map.iter().next()?;
    match (k.as_str(), v) {
        ("Ref", J::String(id)) => Some(Val::Ref(id.clone())),
        ("Fn::Sub", J::String(text)) => Some(Val::Sub(text.clone())),
        ("Fn::GetAtt", J::String(path)) => {
            let (id, attr) = path.split_once('.')?;
            Some(Val::GetAtt(id.to_string(), attr.to_string()))
        }
        ("Fn::GetAtt", J::Array(parts)) => match parts.as_slice() {
            [J::String(id), J::String(attr)] => Some(Val::GetAtt(id.clone(), attr.clone())),
            _ => None,
        },
        _ => None,
    }
}

/// 図から決まった値か（ほかのリソースを指している、ゾーンを選んでいる、など）。
fn derived(v: &Val) -> bool {
    match v {
        Val::Ref(_) | Val::GetAtt(..) | Val::Sub(_) | Val::Zone(_) => true,
        Val::Owned(_, inner) => derived(inner),
        Val::List(items) => items.iter().any(derived),
        Val::Map(entries) => entries.iter().any(|(_, v)| derived(v)),
        _ => false,
    }
}

/// `base` に `over` を重ねる。変えられなかったところの道すじを `kept` に足す。
fn merge(base: &mut Val, over: Val, path: &str, kept: &mut Vec<String>) {
    if let Val::Owned(_, inner) = base {
        return merge(inner, over, path, kept);
    }
    match (base, over) {
        (Val::Map(entries), Val::Map(adds)) => {
            for (key, value) in adds {
                let here = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                match entries.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, old)) => merge(old, value, &here, kept),
                    None => entries.push((key, value)),
                }
            }
        }
        (old, value) => {
            if derived(old) {
                kept.push(path.to_string());
            } else {
                *old = value;
            }
        }
    }
}

/// 部品ごとの詳細設計の値を、その部品のリソースに重ねる。
///
/// - `props.cfn`：主なリソース（論理 ID が部品の ID のもの）
/// - `props.cfnParts`：付随するリソース。キーは、論理 ID から部品の論理 ID を除いた残り
///   （`Function1Role` なら `Role`、`EcsService1TaskDefinition` なら `TaskDefinition`）
pub fn apply(cx: &Ctx, nodes: &[Node], out: &mut Out) {
    for n in nodes {
        let Some(lid) = cx.lid_of(&n.id) else {
            continue;
        };
        if let Some(serde_json::Value::Object(values)) = n.props.get("cfn") {
            overlay_on(cx, n, lid, values, out);
        }
        if let Some(serde_json::Value::Object(parts)) = n.props.get("cfnParts") {
            for (suffix, values) in parts {
                if let serde_json::Value::Object(values) = values
                    && !suffix.is_empty()
                {
                    overlay_on(cx, n, &format!("{lid}{suffix}"), values, out);
                }
            }
        }
    }
}

fn overlay_on(
    cx: &Ctx,
    n: &Node,
    id: &str,
    values: &serde_json::Map<String, serde_json::Value>,
    out: &mut Out,
) {
    {
        // 部品が出したリソースだけ（線から出たものは、線の側で決まる）
        let Some(res) = out
            .resources
            .iter_mut()
            .find(|r| r.id == id && r.owners.contains(&n.id))
        else {
            return;
        };
        let mut kept = Vec::new();
        let over = Val::Map(
            values
                .iter()
                .filter_map(|(k, v)| from_json(v).map(|v| (k.clone(), v)))
                .collect(),
        );
        overlay(res, over, &mut kept);
        if !kept.is_empty() {
            let title = cx.title(&n.id).to_string();
            let title = if res.id == cx.lid(&n.id) {
                title
            } else {
                format!("{title} ({})", res.id)
            };
            let list = kept.join(", ");
            out.notice(
                "adjusted",
                if cx.en {
                    format!(
                        "\"{title}\": {list} is decided by the diagram (lines and boxes), so the value in the details was not used."
                    )
                } else {
                    format!(
                        "「{title}」の {list} は図（線や箱）で決まるので、詳細に書いた値は使っていません。"
                    )
                },
                vec![n.id.clone()],
            );
        }
    }
}

fn overlay(res: &mut Resource, over: Val, kept: &mut Vec<String>) {
    if !matches!(res.props, Val::Map(_)) {
        res.props = Val::Map(Vec::new());
    }
    merge(&mut res.props, over, "", kept);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{att, map, r, s};
    use serde_json::json;

    fn run(base: Val, over: serde_json::Value) -> (Val, Vec<String>) {
        let mut base = base;
        let mut kept = Vec::new();
        merge(&mut base, from_json(&over).unwrap(), "", &mut kept);
        (base, kept)
    }

    #[test]
    fn 書いていない項目は足し_初期値は置きかえる() {
        let (v, kept) = run(
            map(vec![("MemorySize", Val::Num(128))]),
            json!({"MemorySize": 512, "Architectures": ["arm64"], "Description": ""}),
        );
        assert!(kept.is_empty());
        assert_eq!(
            v,
            map(vec![
                ("MemorySize", Val::Num(512)),
                ("Architectures", Val::List(vec![s("arm64")])),
            ])
        );
    }

    #[test]
    fn 図で決まる値は変えずに知らせる() {
        let (v, kept) = run(
            map(vec![("Role", att("Function1Role", "Arn"))]),
            json!({"Role": "arn:aws:iam::1:role/x"}),
        );
        assert_eq!(kept, ["Role"]);
        assert_eq!(v, map(vec![("Role", att("Function1Role", "Arn"))]));
    }

    #[test]
    fn 付随するリソースにも重ねられ_線から出たものには重ねない() {
        let g: crate::model::Graph = serde_json::from_value(json!({"nodes":[
            {"id":"lambda-1","kind":"lambda","title":"","props":{
                "cfnParts":{"Role":{"MaxSessionDuration":7200},"ToTable1Policy":{"PolicyName":"x"}}}},
            {"id":"dynamodb-1","kind":"dynamodb","title":"","props":{}}
        ],"edges":[{"id":"e1","source":"lambda-1","target":"dynamodb-1"}]}))
        .unwrap();
        let code = crate::generate(&g).code;
        assert!(code.contains("MaxSessionDuration: 7200"));
        assert!(code.contains("PolicyName: Function1ToTable1"));
    }

    #[test]
    fn 参照の書き方は_参照として持つ() {
        let (v, _) = run(
            map(vec![]),
            json!({"Role": {"Fn::GetAtt": ["MyRole", "Arn"]}, "Bucket": {"Ref": "Bucket1"}}),
        );
        assert_eq!(
            v,
            map(vec![
                ("Bucket", r("Bucket1")),
                ("Role", att("MyRole", "Arn"))
            ])
        );
    }

    #[test]
    fn オブジェクトは中身ごとに重ねる() {
        let (v, kept) = run(
            map(vec![(
                "DistributionConfig",
                map(vec![
                    ("Enabled", Val::Bool(true)),
                    ("WebACLId", r("WebAcl1")),
                ]),
            )]),
            json!({"DistributionConfig": {"Comment": "shop", "WebACLId": "x"}}),
        );
        assert_eq!(kept, ["DistributionConfig.WebACLId"]);
        assert_eq!(
            v,
            map(vec![(
                "DistributionConfig",
                map(vec![
                    ("Enabled", Val::Bool(true)),
                    ("WebACLId", r("WebAcl1")),
                    ("Comment", s("shop")),
                ])
            )])
        );
    }
}
