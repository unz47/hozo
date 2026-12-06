//! 中間データを CDK（TypeScript、L1 コンストラクト）にする。
//!
//! リソースは `new lambda.CfnFunction(this, "論理 ID", { ... })` で書く。論理 ID は CloudFormation と同じになる
//! （スタックのすぐ下に置いたコンストラクトは、ID がそのまま論理 ID になる）。
//! プロパティ名は CDK の書き方（`memorySize` など）に変え、参照は `function1.attrArn` のように書く。
//! 変数は、使う前に宣言してある必要があるので、参照される側を先に並べる。

use std::collections::{BTreeSet, HashMap};

use crate::cfn::Emitted;
use crate::ir::{Group, Resource, Val};
use crate::model::{Block, Mark, Section};
use crate::shape::{self, Shape, camel, pascal};

/// 参照の書き方を決めるための、論理 ID ごとの情報。
struct Names<'a> {
    /// 論理 ID → 変数名。
    vars: HashMap<&'a str, String>,
    /// パラメータの論理 ID → 型。
    params: HashMap<&'a str, String>,
}

impl Names<'_> {
    fn var(&self, id: &str) -> String {
        self.vars.get(id).cloned().unwrap_or_else(|| camel(id))
    }
}

/// 疑似パラメータ（`AWS::Region` など）の書き方。
fn pseudo(name: &str) -> Option<&'static str> {
    Some(match name {
        "AWS::Region" => "cdk.Aws.REGION",
        "AWS::AccountId" => "cdk.Aws.ACCOUNT_ID",
        "AWS::Partition" => "cdk.Aws.PARTITION",
        "AWS::URLSuffix" => "cdk.Aws.URL_SUFFIX",
        "AWS::StackName" => "cdk.Aws.STACK_NAME",
        "AWS::StackId" => "cdk.Aws.STACK_ID",
        "AWS::NoValue" => "cdk.Aws.NO_VALUE",
        _ => return None,
    })
}

/// TypeScript の予約語など、変数名に使えないもの。
const TAKEN: [&str; 12] = [
    "cdk",
    "scope",
    "id",
    "props",
    "app",
    "this",
    "new",
    "default",
    "delete",
    "function",
    "import",
    "constructs",
];

/// `AWS::Lambda::Function` → (`lambda`、`aws-cdk-lib/aws-lambda`、`CfnFunction`)。
fn class(typ: &str) -> (String, String, String) {
    let mut parts = typ.split("::").skip(1);
    let service = parts.next().unwrap_or("").to_ascii_lowercase();
    let name = parts.next().unwrap_or("");
    (
        service.clone(),
        format!("aws-cdk-lib/aws-{service}"),
        format!("Cfn{name}"),
    )
}

fn ident(k: &str) -> bool {
    let mut c = k.chars();
    c.next()
        .is_some_and(|f| f.is_ascii_alphabetic() || f == '_' || f == '$')
        && c.all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '$')
}

fn quote(t: &str) -> String {
    serde_json::to_string(t).unwrap_or_else(|_| "\"\"".into())
}

/// テンプレートリテラルの中の、そのままの文字。
fn literal(t: &str) -> String {
    t.replace('\\', "\\\\")
        .replace('`', "\\`")
        .replace("${", "\\${")
}

/// 参照される側を先に並べる。並べ方は、種類（部品・権限・配線）と、もとの順。
fn order(resources: &[Resource]) -> Vec<&Resource> {
    let ids: HashMap<&str, usize> = resources
        .iter()
        .enumerate()
        .map(|(i, r)| (r.id.as_str(), i))
        .collect();
    let deps: Vec<BTreeSet<usize>> = resources
        .iter()
        .map(|r| {
            r.deps()
                .iter()
                .filter_map(|d| ids.get(d.as_str()).copied())
                .collect()
        })
        .collect();
    let key = |i: usize| (resources[i].group, resources[i].order, i);
    let mut done = vec![false; resources.len()];
    let mut out = Vec::new();
    while out.len() < resources.len() {
        // 待っているものがない中で、いちばん前のもの。循環があれば（build が止めるはずだが）、残りの先頭を出す
        let next = (0..resources.len())
            .filter(|&i| !done[i] && deps[i].iter().all(|&d| done[d] || d == i))
            .min_by_key(|&i| key(i))
            .or_else(|| {
                (0..resources.len())
                    .filter(|&i| !done[i])
                    .min_by_key(|&i| key(i))
            });
        let Some(i) = next else { break };
        done[i] = true;
        out.push(&resources[i]);
    }
    out
}

struct Writer<'a> {
    out: Emitted,
    names: Names<'a>,
}

impl Writer<'_> {
    fn push(&mut self, line: String) {
        self.out.lines.push(line);
    }

    fn mark(&mut self, owner: Option<&str>, start: usize) {
        if let Some(owner) = owner {
            self.out.marks.push(Mark {
                owner: owner.to_string(),
                start,
                end: self.out.lines.len(),
            });
        }
    }

    /// 参照の書き方。`num` なら数として使う。
    fn reference(&self, v: &Val, want: &Shape) -> String {
        let text = match v {
            Val::Ref(id) => match pseudo(id) {
                Some(p) => p.to_string(),
                None => match self.names.params.get(id.as_str()) {
                    Some(t) if t == "Number" => {
                        return format!("{}.valueAsNumber", self.names.var(id));
                    }
                    Some(t) if t.starts_with("List<") || t == "CommaDelimitedList" => {
                        return format!("{}.valueAsList", self.names.var(id));
                    }
                    Some(_) => format!("{}.valueAsString", self.names.var(id)),
                    None => format!("{}.ref", self.names.var(id)),
                },
            },
            Val::GetAtt(id, name) => format!("{}.attr{}", self.names.var(id), pascal(name)),
            _ => String::new(),
        };
        if *want == Shape::Num {
            format!("cdk.Token.asNumber({text})")
        } else {
            text
        }
    }

    /// `${論理ID.属性}` を含む文字列を、テンプレートリテラルにする。
    fn sub(&self, text: &str) -> String {
        let mut out = String::from("`");
        let mut rest = text;
        while let Some(start) = rest.find("${") {
            out.push_str(&literal(&rest[..start]));
            let after = &rest[start + 2..];
            let Some(end) = after.find('}') else {
                out.push_str(&literal(&rest[start..]));
                rest = "";
                break;
            };
            let name = &after[..end];
            if let Some(lit) = name.strip_prefix('!') {
                // `${!Literal}` は、そのままの `${Literal}`
                out.push_str(&literal(&format!("${{{lit}}}")));
            } else {
                let v = match name.split_once('.') {
                    Some((id, attr)) => Val::GetAtt(id.to_string(), attr.to_string()),
                    None => Val::Ref(name.to_string()),
                };
                out.push_str(&format!("${{{}}}", self.reference(&v, &Shape::Str)));
            }
            rest = &after[end + 1..];
        }
        out.push_str(&literal(rest));
        out.push('`');
        out
    }

    /// 1 行で書ける値。`shape` は、型を合わせるのに使う。
    fn scalar(&self, v: &Val, want: &Shape) -> String {
        match (v, want) {
            (Val::Str(t), Shape::Num) if t.trim().parse::<f64>().is_ok() => t.trim().to_string(),
            (Val::Str(t), Shape::Bool) if t == "true" || t == "false" => t.clone(),
            (Val::Num(n), Shape::Str) => quote(&n.to_string()),
            (Val::Bool(b), Shape::Str) => quote(&b.to_string()),
            (Val::Str(t), _) => quote(t),
            (Val::Text(t), _) => quote(t),
            (Val::Num(n), _) => n.to_string(),
            (Val::Bool(b), _) => b.to_string(),
            (Val::Ref(_) | Val::GetAtt(..), _) => self.reference(v, want),
            (Val::Sub(t), _) => self.sub(t),
            (Val::Zone(i), _) => format!("cdk.Fn.select({i}, cdk.Fn.getAzs())"),
            (Val::List(_), _) => "[]".into(),
            (Val::Map(_), _) => "{}".into(),
            (Val::Owned(_, inner), _) => self.scalar(inner, want),
        }
    }

    fn key(&self, k: &str, parent: &Shape) -> String {
        if parent.keeps_keys() {
            if ident(k) { k.to_string() } else { quote(k) }
        } else {
            camel(k)
        }
    }

    /// `key: value,` の形で書く。`parent` は、このキーを持つオブジェクトの形。
    fn entry(&mut self, k: &str, value: &Val, parent: &Shape, indent: usize) {
        let (owner, v) = unwrap(value);
        let start = self.out.lines.len();
        let head = format!("{}{}:", pad(indent), self.key(k, parent));
        let shape = match parent {
            Shape::Map(inner) => inner.as_ref(),
            _ => parent.field(k),
        };
        self.value(head, v, shape, indent, ",");
        self.mark(owner, start);
    }

    /// 値を書く。`head` は値の前に置く文字（`key:` か空）、`tail` は後ろに置く文字。
    fn value(&mut self, head: String, v: &Val, shape: &Shape, indent: usize, tail: &str) {
        let sep = if head.trim().is_empty() { "" } else { " " };
        match v {
            // CloudFormation の関数のまま書いてあるもの
            Val::Map(entries) if entries.len() == 1 && entries[0].0 == "Fn::Base64" => {
                let inner = self.scalar(unwrap(&entries[0].1).1, &Shape::Str);
                self.push(format!("{head}{sep}cdk.Fn.base64({inner}){tail}"));
            }
            Val::Map(entries) if !entries.is_empty() => {
                self.push(format!("{head}{sep}{{"));
                for (k, child) in entries {
                    self.entry(k, child, shape, indent + 2);
                }
                self.push(format!("{}}}{tail}", pad(indent)));
            }
            Val::List(items) if !items.is_empty() => {
                let simple = items
                    .iter()
                    .all(|i| !matches!(unwrap(i).1, Val::Map(_) | Val::List(_) | Val::Text(_)));
                let inline: Vec<String> = items
                    .iter()
                    .map(|i| self.scalar(unwrap(i).1, shape))
                    .collect();
                let one = format!("{head}{sep}[{}]{tail}", inline.join(", "));
                let owned = items.iter().any(|i| matches!(i, Val::Owned(..)));
                if simple && !owned && one.len() <= 100 {
                    self.push(one);
                    return;
                }
                self.push(format!("{head}{sep}["));
                for item in items {
                    let (owner, inner) = unwrap(item);
                    let start = self.out.lines.len();
                    self.value(pad(indent + 2), inner, shape, indent + 2, ",");
                    self.mark(owner, start);
                }
                self.push(format!("{}]{tail}", pad(indent)));
            }
            Val::Text(text) if text.trim_end_matches('\n').contains('\n') => {
                // 行ごとの文字列を、改行でつなぐ（字下げが中身に入らないように）
                self.push(format!("{head}{sep}["));
                for line in text.lines() {
                    self.push(format!("{}{},", pad(indent + 2), quote(line)));
                }
                let end = if text.ends_with('\n') {
                    " + \"\\n\""
                } else {
                    ""
                };
                self.push(format!("{}].join(\"\\n\"){end}{tail}", pad(indent)));
            }
            other => {
                // 先頭が字下げだけのとき（配列の要素）は、字下げのすぐあとに値を書く
                let lead = if head.trim().is_empty() {
                    head
                } else {
                    format!("{head} ")
                };
                self.push(format!("{lead}{}{tail}", self.scalar(other, shape)));
            }
        }
    }
}

fn pad(n: usize) -> String {
    " ".repeat(n)
}

fn unwrap(v: &Val) -> (Option<&str>, &Val) {
    match v {
        Val::Owned(owner, inner) => (Some(owner.as_str()), unwrap(inner).1),
        other => (None, other),
    }
}

fn policy_name(p: &str) -> &'static str {
    match p {
        "Delete" => "DELETE",
        "Snapshot" => "SNAPSHOT",
        "RetainExceptOnCreate" => "RETAIN_EXCEPT_ON_CREATE",
        _ => "RETAIN",
    }
}

pub fn emit(params: &[(String, Val)], resources: &[Resource], en: bool) -> Emitted {
    if resources.is_empty() {
        return Emitted::default();
    }
    // 変数名。論理 ID から作り、重なるものには _ を足す
    let mut used: BTreeSet<String> = TAKEN.iter().map(|t| t.to_string()).collect();
    let mut modules = BTreeSet::new();
    for r in resources {
        let (alias, path, _) = class(r.typ);
        used.insert(alias.clone());
        modules.insert((alias, path));
    }
    let mut vars = HashMap::new();
    let ids = params
        .iter()
        .map(|(n, _)| n.as_str())
        .chain(resources.iter().map(|r| r.id.as_str()));
    for id in ids {
        let mut v = camel(id);
        while !used.insert(v.clone()) {
            v.push('_');
        }
        vars.insert(id, v);
    }
    let param_types = params
        .iter()
        .map(|(n, def)| {
            let t = match def {
                Val::Map(e) => e
                    .iter()
                    .find(|(k, _)| k == "Type")
                    .and_then(|(_, v)| match v {
                        Val::Str(t) => Some(t.clone()),
                        _ => None,
                    }),
                _ => None,
            };
            (n.as_str(), t.unwrap_or_else(|| "String".into()))
        })
        .collect();
    let mut w = Writer {
        out: Emitted::default(),
        names: Names {
            vars,
            params: param_types,
        },
    };

    w.push("import * as cdk from \"aws-cdk-lib\";".into());
    w.push("import type { Construct } from \"constructs\";".into());
    for (alias, path) in &modules {
        w.push(format!("import * as {alias} from \"{path}\";"));
    }
    w.push(String::new());
    w.push("export class AppStack extends cdk.Stack {".into());
    w.push("  constructor(scope: Construct, id: string, props?: cdk.StackProps) {".into());
    w.push("    super(scope, id, props);".into());

    if !params.is_empty() {
        w.push(String::new());
        w.push(format!(
            "    // {}",
            if en {
                "Values passed in when deploying"
            } else {
                "デプロイのときに渡す値"
            }
        ));
        for (name, def) in params {
            let var = w.names.var(name);
            w.value(
                format!(
                    "    const {var} = new cdk.CfnParameter(this, {},",
                    quote(name)
                ),
                def,
                &Shape::Any,
                4,
                ");",
            );
        }
    }

    let mut groups: std::collections::BTreeMap<Group, (usize, usize, usize)> = Default::default();
    for res in order(resources) {
        w.push(String::new());
        let start = w.out.lines.len();
        if !res.comment.is_empty() {
            w.push(format!("    // {}", res.comment));
        }
        let (alias, _, class_name) = class(res.typ);
        let var = w.names.var(&res.id);
        let shape = shape::of(res.typ);
        let open = format!(
            "    const {var} = new {alias}.{class_name}(this, {},",
            quote(&res.id)
        );
        match &res.props {
            Val::Map(e) if e.is_empty() => w.push(format!("{open} {{}});")),
            props => w.value(open, props, shape, 4, ");"),
        }
        for d in &res.depends_on {
            let dep = w.names.var(d);
            w.push(format!("    {var}.addDependency({dep});"));
        }
        if let Some(p) = res.deletion_policy {
            w.push(format!(
                "    {var}.cfnOptions.deletionPolicy = cdk.CfnDeletionPolicy.{};",
                policy_name(p)
            ));
        }
        if let Some(p) = res.update_replace_policy {
            w.push(format!(
                "    {var}.cfnOptions.updateReplacePolicy = cdk.CfnDeletionPolicy.{};",
                policy_name(p)
            ));
        }
        let end = w.out.lines.len();
        w.out.blocks.push(Block {
            id: res.id.clone(),
            typ: res.typ.to_string(),
            group: res.group,
            owners: res.owners.clone(),
            title: res.comment.clone(),
            start,
            end,
        });
        let g = groups.entry(res.group).or_insert((start, end, 0));
        g.0 = g.0.min(start);
        g.1 = g.1.max(end);
        g.2 += 1;
    }
    w.push("  }".into());
    w.push("}".into());
    w.push(String::new());
    w.push("const app = new cdk.App();".into());
    w.push("new AppStack(app, \"AppStack\");".into());

    let mut sections: Vec<Section> = groups
        .into_iter()
        .map(|(group, (start, end, count))| Section {
            group,
            start,
            end,
            count,
        })
        .collect();
    sections.sort_by_key(|s| s.group);
    w.out.sections = sections;
    w.out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{att, map, r, s, sub};

    fn res(id: &str, typ: &'static str, group: Group, props: Val) -> Resource {
        Resource::new(id, typ, group, "n", "", props)
    }

    #[test]
    fn 参照される側を先に書き_名前と参照を_cdk_の形にする() {
        let all = vec![
            res(
                "Function1",
                "AWS::Lambda::Function",
                Group::Part,
                map(vec![
                    ("Role", att("Function1Role", "Arn")),
                    ("MemorySize", s("256")),
                    (
                        "Environment",
                        map(vec![("Variables", map(vec![("TABLE_NAME", r("Table1"))]))]),
                    ),
                ]),
            ),
            res("Table1", "AWS::DynamoDB::Table", Group::Part, map(vec![])),
            res(
                "Function1Role",
                "AWS::IAM::Role",
                Group::Permission,
                map(vec![(
                    "AssumeRolePolicyDocument",
                    map(vec![("Version", s("2012-10-17"))]),
                )]),
            ),
            res(
                "Policy1",
                "AWS::IAM::Policy",
                Group::Permission,
                map(vec![(
                    "PolicyName",
                    sub("${AWS::StackName}-${Table1.Arn}/*"),
                )]),
            ),
        ];
        let text = emit(&[], &all, false).lines.join("\n");
        let at = |t: &str| {
            text.find(t)
                .unwrap_or_else(|| panic!("{t} がない:\n{text}"))
        };
        assert!(at("const function1Role") < at("const function1 "));
        assert!(text.contains("role: function1Role.attrArn,"));
        assert!(text.contains("memorySize: 256,"));
        assert!(text.contains("TABLE_NAME: table1.ref,"));
        assert!(text.contains("Version: \"2012-10-17\","));
        assert!(text.contains("policyName: `${cdk.Aws.STACK_NAME}-${table1.attrArn}/*`,"));
        assert!(text.contains("import * as iam from \"aws-cdk-lib/aws-iam\";"));
        assert!(text.contains("new dynamodb.CfnTable(this, \"Table1\", {});"));
    }
}
