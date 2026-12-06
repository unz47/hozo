//! 中間データ。CloudFormation の形をしたリソースの一覧。
//!
//! 他のリソースへの参照は文字列ではなく `Ref`・`GetAtt`・`Sub` として持つ。
//! 3 形式で書き方が違うので、書き出すときにそれぞれの形にする。

use serde::Serialize;

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Str(String),
    /// 複数行の文字列（埋めこむコードなど）。
    Text(String),
    Num(i64),
    Bool(bool),
    List(Vec<Val>),
    Map(Vec<(String, Val)>),
    Ref(String),
    GetAtt(String, String),
    /// `${論理ID.属性}` を含む文字列。
    Sub(String),
    /// リージョンの、何番めかのアベイラビリティゾーン（0 始まり）。
    Zone(usize),
    /// この値が、図のどの要素（線など）から来たかの印。書き出した行と図を対応づけるのに使う。
    Owned(String, Box<Val>),
}

pub fn s(v: &str) -> Val {
    Val::Str(v.to_string())
}
pub fn map(entries: Vec<(&str, Val)>) -> Val {
    Val::Map(
        entries
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
    )
}
pub fn list(items: Vec<Val>) -> Val {
    Val::List(items)
}
pub fn r(id: &str) -> Val {
    Val::Ref(id.to_string())
}
pub fn att(id: &str, name: &str) -> Val {
    Val::GetAtt(id.to_string(), name.to_string())
}
pub fn sub(v: &str) -> Val {
    Val::Sub(v.to_string())
}
pub fn zone(i: usize) -> Val {
    Val::Zone(i)
}
pub fn owned(owner: &str, v: Val) -> Val {
    Val::Owned(owner.to_string(), Box::new(v))
}

impl Val {
    /// この値が参照している論理 ID を集める。
    pub fn deps(&self, out: &mut Vec<String>) {
        match self {
            Val::Ref(id) | Val::GetAtt(id, _) => {
                if !id.starts_with("AWS::") {
                    out.push(id.clone());
                }
            }
            Val::Sub(text) => {
                let mut rest = text.as_str();
                while let Some(start) = rest.find("${") {
                    let after = &rest[start + 2..];
                    let Some(end) = after.find('}') else { break };
                    let name = after[..end].split('.').next().unwrap_or("");
                    if !name.is_empty() && !name.starts_with("AWS::") {
                        out.push(name.to_string());
                    }
                    rest = &after[end + 1..];
                }
            }
            Val::List(items) => items.iter().for_each(|v| v.deps(out)),
            Val::Map(entries) => entries.iter().for_each(|(_, v)| v.deps(out)),
            Val::Owned(_, v) => v.deps(out),
            _ => {}
        }
    }
}

/// コードの中での種類。画面で分けて見せるのに使う。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    /// 部品そのもの（関数、テーブル、バケット、キュー）。
    Part,
    /// 権限（ロール、ポリシー、呼び出し許可）。
    Permission,
    /// 配線（イベントの受け渡しの設定）。
    Wiring,
}

#[derive(Clone, Debug)]
pub struct Resource {
    pub id: String,
    pub typ: &'static str,
    pub group: Group,
    /// 図のどの要素から来たか（部品または線の ID）。
    pub owners: Vec<String>,
    /// 人が読むための 1 行（コメントとして出す）。
    pub comment: String,
    pub props: Val,
    pub depends_on: Vec<String>,
    /// スタックから外した・消したときの扱い（`DeletionPolicy`）。`None` なら書かない（CloudFormation の既定）。
    pub deletion_policy: Option<&'static str>,
    /// 更新で作り直しになったときの、古いほうの扱い（`UpdateReplacePolicy`）。`None` なら書かない。
    pub update_replace_policy: Option<&'static str>,
    /// 同じ種類の中での並び順。
    pub order: usize,
}

impl Resource {
    /// 並び順（`order`）は、`Out::add` が入れる。
    pub fn new(
        id: &str,
        typ: &'static str,
        group: Group,
        owner: &str,
        comment: &str,
        props: Val,
    ) -> Self {
        Resource {
            id: id.to_string(),
            typ,
            group,
            owners: vec![owner.to_string()],
            comment: comment.to_string(),
            props,
            depends_on: Vec::new(),
            deletion_policy: None,
            update_replace_policy: None,
            order: 0,
        }
    }
    /// 先にできていないと困るリソース（`DependsOn`）を足す。
    pub fn after(mut self, ids: Vec<String>) -> Self {
        self.depends_on.extend(ids);
        self
    }
    /// 消すとき・作り直すときの扱いを書く（`Retain`・`Snapshot`・`Delete` など）。
    /// 書かないほうは `None` を渡す。データを持つ部品（rds・efs・opensearch・dynamodb・s3）が使う。
    pub fn keep(
        mut self,
        on_delete: Option<&'static str>,
        on_replace: Option<&'static str>,
    ) -> Self {
        self.deletion_policy = on_delete;
        self.update_replace_policy = on_replace;
        self
    }
    pub fn deps(&self) -> Vec<String> {
        let mut out = self.depends_on.clone();
        self.props.deps(&mut out);
        out
    }
}
