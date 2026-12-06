//! 中間データを CloudFormation の YAML にする。
//!
//! YAML は自分で書き出している。`!GetAtt` などの短い書き方を使いたいのと、
//! どの行が図のどの要素から来たかを記録したいため。

use crate::ir::{Group, Resource, Val};
use crate::model::{Block, Mark, Section};

#[derive(Default)]
pub struct Emitted {
    pub lines: Vec<String>,
    pub blocks: Vec<Block>,
    pub marks: Vec<Mark>,
    pub sections: Vec<Section>,
}

const SECTIONS: [(Group, &str, &str); 3] = [
    (Group::Part, "部品", "Parts"),
    (Group::Permission, "権限", "Permissions"),
    (Group::Wiring, "配線", "Wiring"),
];

/// リソースは、種類（部品・権限・配線）ごとにまとめて並べる。
pub fn emit(params: &[(String, Val)], resources: &[Resource], en: bool) -> Emitted {
    let mut out = Emitted::default();
    if resources.is_empty() {
        return out;
    }
    out.lines
        .push("AWSTemplateFormatVersion: \"2010-09-09\"".into());
    if !params.is_empty() {
        out.lines.push(String::new());
        out.lines.push("Parameters:".into());
        for (name, v) in params {
            entry(&mut out, name, v, 2);
        }
    }
    out.lines.push(String::new());
    out.lines.push("Resources:".into());
    for (group, ja, english) in SECTIONS {
        let label = if en { english } else { ja };
        let mut items: Vec<&Resource> = resources.iter().filter(|r| r.group == group).collect();
        if items.is_empty() {
            continue;
        }
        items.sort_by_key(|r| r.order);
        let section_start = out.lines.len();
        let count = items.len();
        out.lines.push(format!("  # ── {label} ──"));
        for res in items {
            out.lines.push(String::new());
            let start = out.lines.len();
            if !res.comment.is_empty() {
                out.lines.push(format!("  # {}", res.comment));
            }
            out.lines.push(format!("  {}:", res.id));
            out.lines.push(format!("    Type: {}", res.typ));
            if !res.depends_on.is_empty() {
                out.lines.push("    DependsOn:".into());
                for d in &res.depends_on {
                    out.lines.push(format!("      - {d}"));
                }
            }
            if let Some(policy) = res.deletion_policy {
                out.lines.push(format!("    DeletionPolicy: {policy}"));
            }
            if let Some(policy) = res.update_replace_policy {
                out.lines.push(format!("    UpdateReplacePolicy: {policy}"));
            }
            entry(&mut out, "Properties", &res.props, 4);
            out.blocks.push(Block {
                id: res.id.clone(),
                typ: res.typ.to_string(),
                group: res.group,
                owners: res.owners.clone(),
                title: res.comment.clone(),
                start,
                end: out.lines.len(),
            });
        }
        out.sections.push(Section {
            group,
            start: section_start,
            end: out.lines.len(),
            count,
        });
        out.lines.push(String::new());
    }
    while out.lines.last().is_some_and(|l| l.is_empty()) {
        out.lines.pop();
    }
    out
}

fn pad(n: usize) -> String {
    " ".repeat(n)
}

/// `Owned` の印を外し、印があれば持ち主を返す。
fn unwrap(v: &Val) -> (Option<&str>, &Val) {
    match v {
        Val::Owned(owner, inner) => (Some(owner.as_str()), unwrap(inner).1),
        other => (None, other),
    }
}

fn entry(out: &mut Emitted, key: &str, value: &Val, indent: usize) {
    let (owner, v) = unwrap(value);
    let start = out.lines.len();
    let head = format!("{}{}:", pad(indent), key_text(key));
    match v {
        Val::Map(entries) if !entries.is_empty() => {
            out.lines.push(head);
            for (k, child) in entries {
                entry(out, k, child, indent + 2);
            }
        }
        Val::List(items) if !items.is_empty() => {
            out.lines.push(head);
            for item in items {
                element(out, item, indent + 2);
            }
        }
        Val::Text(text) => {
            out.lines.push(format!("{head} |"));
            for line in text.lines() {
                out.lines.push(
                    format!("{}{}", pad(indent + 2), line)
                        .trim_end()
                        .to_string(),
                );
            }
        }
        other => out.lines.push(format!("{head} {}", scalar(other))),
    }
    if let Some(owner) = owner {
        out.marks.push(Mark {
            owner: owner.to_string(),
            start,
            end: out.lines.len(),
        });
    }
}

fn element(out: &mut Emitted, value: &Val, indent: usize) {
    let (owner, v) = unwrap(value);
    let start = out.lines.len();
    match v {
        Val::Map(entries) if !entries.is_empty() => {
            for (k, child) in entries {
                entry(out, k, child, indent + 2);
            }
            // 最初の行の頭を「- 」に替える
            let first = &mut out.lines[start];
            first.replace_range(indent..indent + 2, "- ");
        }
        other => out
            .lines
            .push(format!("{}- {}", pad(indent), scalar(other))),
    }
    if let Some(owner) = owner {
        out.marks.push(Mark {
            owner: owner.to_string(),
            start,
            end: out.lines.len(),
        });
    }
}

fn scalar(v: &Val) -> String {
    match v {
        Val::Str(t) => string(t),
        Val::Text(t) => quote(t),
        Val::Num(n) => n.to_string(),
        Val::Bool(b) => b.to_string(),
        Val::Ref(id) => format!("!Ref {id}"),
        Val::GetAtt(id, name) => format!("!GetAtt {id}.{name}"),
        Val::Sub(t) => format!("!Sub {}", quote(t)),
        Val::Zone(i) => format!("!Select [{i}, !GetAZs \"\"]"),
        Val::List(_) => "[]".into(),
        Val::Map(_) => "{}".into(),
        Val::Owned(_, inner) => scalar(inner),
    }
}

const WORDS: [&str; 11] = [
    "true", "false", "yes", "no", "on", "off", "null", "y", "n", "~", "",
];

/// 引用符なしで書いても、文字列として読まれるか。
fn plain(t: &str) -> bool {
    let mut chars = t.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_./:*-".contains(c))
        && !t.ends_with(':')
        && !WORDS.contains(&t.to_ascii_lowercase().as_str())
}

fn quote(t: &str) -> String {
    let mut out = String::with_capacity(t.len() + 2);
    out.push('"');
    for c in t.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn string(t: &str) -> String {
    if plain(t) { t.to_string() } else { quote(t) }
}

fn key_text(k: &str) -> String {
    if plain(k) && !k.contains(':') {
        k.to_string()
    } else {
        quote(k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 消すときの扱いは_書いたときだけ出る() {
        use crate::ir::{map, s};
        let props = map(vec![("Engine", s("postgres"))]);
        let db = |id| {
            Resource::new(
                id,
                "AWS::RDS::DBInstance",
                Group::Part,
                "rds-1",
                "",
                props.clone(),
            )
        };
        let all = [db("A"), db("B").keep(Some("Snapshot"), Some("Retain"))];
        let text = emit(&[], &all, false).lines.join("\n");
        assert_eq!(text.matches("DeletionPolicy").count(), 1);
        assert!(text.contains(
            "  B:\n    Type: AWS::RDS::DBInstance\n    DeletionPolicy: Snapshot\n    UpdateReplacePolicy: Retain\n    Properties:"
        ));
    }

    #[test]
    fn 文字列は必要なときだけ引用符で囲む() {
        assert_eq!(string("AWS::Lambda::Function"), "AWS::Lambda::Function");
        assert_eq!(string("s3:ObjectCreated:*"), "s3:ObjectCreated:*");
        assert_eq!(string("2012-10-17"), "\"2012-10-17\"");
        assert_eq!(string("no"), "\"no\"");
        assert_eq!(string("*"), "\"*\"");
        assert_eq!(string("a \"b\""), "\"a \\\"b\\\"\"");
        assert_eq!(key_text("aws:SourceAccount"), "\"aws:SourceAccount\"");
    }
}
