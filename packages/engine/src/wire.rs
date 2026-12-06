//! 部品のファイルから使う、共通の道具。
//!
//! - `Ctx`：図を読む（論理 ID、呼び名、箱、届いた環境変数と「伝えたこと」）
//! - `Wire`：1 本の線。ポリシー・環境変数・相手への伝言を足す
//! - `Out`：出すもの（リソース、パラメータ、お知らせ）をためる

use std::collections::{HashMap, HashSet};

use crate::ir::{Group, Resource, Val, list, map, owned, r, s};
use crate::model::{Edge, Graph, Node, Notice, Permission};
use crate::parts;

/// 処理の部品（関数・コンテナ・サーバー）。ロールと環境変数を持つ。
/// source がこのどれかの線は target 側のファイルが、それ以外の線は source 側のファイルが処理する。
pub const COMPUTE: [&str; 4] = ["lambda", "ecs", "ec2", "apprunner"];

pub fn is_compute(kind: &str) -> bool {
    COMPUTE.contains(&kind)
}

/// 部品が持つロールの論理 ID。`Wire::policy` のポリシーはここに付く。
/// 処理の部品のほか、自分のロールで相手を使う部品（apigw、appsync、firehose、stepfunctions）も
/// この決まり（`{id}Role`）でロールを出す。
pub fn role_id(kind: &str, lid: &str) -> String {
    match kind {
        "ecs" => format!("{lid}TaskRole"),
        "apprunner" => format!("{lid}InstanceRole"),
        _ => format!("{lid}Role"),
    }
}

/// 処理の部品の、環境変数を書きこむリソースの論理 ID。循環を調べるのに使う。
pub fn env_holder_id(kind: &str, lid: &str) -> String {
    match kind {
        "ecs" => format!("{lid}TaskDefinition"),
        _ => lid.to_string(),
    }
}

pub fn statement(actions: &[&str], resource: Val) -> Val {
    let action = if actions.len() == 1 {
        s(actions[0])
    } else {
        list(actions.iter().map(|a| s(a)).collect())
    };
    map(vec![
        ("Effect", s("Allow")),
        ("Action", action),
        ("Resource", resource),
    ])
}

pub fn document(statements: Vec<Val>) -> Val {
    map(vec![
        ("Version", s("2012-10-17")),
        ("Statement", list(statements)),
    ])
}

/// ステートメントの `Action` を集める。
pub fn collect_actions(statements: &[Val], out: &mut Vec<String>) {
    for st in statements {
        let Val::Map(entries) = st else { continue };
        for (k, v) in entries {
            if k != "Action" {
                continue;
            }
            match v {
                Val::Str(a) => out.push(a.clone()),
                Val::List(items) => out.extend(items.iter().filter_map(|i| match i {
                    Val::Str(a) => Some(a.clone()),
                    _ => None,
                })),
                _ => {}
            }
        }
    }
}

/// リソース側のポリシー（キュー・バケット・トピックのポリシー）に入れるステートメントを伝えるキー。
const POLICY: &str = "policy";

/// リソース側のポリシーの論理 ID（`{部品}Policy`）。
pub fn resource_policy_id(lid: &str) -> String {
    format!("{lid}Policy")
}

/// 環境変数の候補。循環するものは、あとで外す。
pub struct EnvVar {
    /// 環境変数を書きこむリソースの論理 ID。
    pub(crate) func: String,
    pub(crate) name: String,
    /// 値が指す相手の論理 ID。
    pub(crate) target: String,
    pub(crate) value: Val,
    pub(crate) edge: String,
    pub(crate) func_node: String,
    pub(crate) target_node: String,
}

/// 線の処理から、部品のリソースを出す処理へ伝えること。
/// 例：「このテーブルはストリームが要る」「このバケットの通知先はこの関数」。
#[derive(Clone, Debug)]
pub struct Fact {
    /// 何の話か。読む側の部品のファイルが決める。
    pub key: &'static str,
    /// もとになった線の ID。
    pub edge: String,
    /// 線の反対側の部品の、論理 ID。
    pub other: String,
    /// 線の反対側の部品の ID。
    pub other_node: String,
    pub value: Val,
    /// 先にできていないと困るリソース（権限など）の論理 ID。
    pub depends_on: Vec<String>,
}

/// 出すものをためる場所。
#[derive(Default)]
pub struct Out {
    pub(crate) params: Vec<(String, Val)>,
    pub(crate) resources: Vec<Resource>,
    pub(crate) permissions: Vec<Permission>,
    pub(crate) notices: Vec<Notice>,
    pub(crate) envs: Vec<EnvVar>,
    pub(crate) facts: HashMap<String, Vec<Fact>>,
    /// いま処理している部品・線の並び順。
    pub(crate) order: usize,
}

impl Out {
    /// リソースを足す。並び順は、いま処理している部品・線のものになる。
    pub fn add(&mut self, mut res: Resource) {
        res.order = self.order;
        self.resources.push(res);
    }
    /// テンプレートのパラメータを足す。
    pub fn param(&mut self, name: &str, def: Val) {
        self.params.push((name.to_string(), def));
    }
    /// お知らせを足す。`kind` は `adjusted`（自動で補った・合わせた）か `pending`（まだコードに出ない）。
    pub fn notice(&mut self, kind: &'static str, text: String, ids: Vec<String>) {
        self.notices.push(Notice { kind, text, ids });
    }
}

pub struct Ctx<'a> {
    /// 言葉が英語か（コメントとお知らせ）。
    pub en: bool,
    graph: &'a Graph,
    ids: HashMap<&'a str, String>,
    nodes: HashMap<&'a str, &'a Node>,
    pub(crate) facts: HashMap<String, Vec<Fact>>,
    pub(crate) envs: Vec<EnvVar>,
}

impl<'a> Ctx<'a> {
    pub(crate) fn new(graph: &'a Graph) -> Self {
        let mut cx = Ctx {
            en: graph.lang == "en",
            graph,
            ids: HashMap::new(),
            nodes: HashMap::new(),
            facts: HashMap::new(),
            envs: Vec::new(),
        };
        // 論理 ID は部品の ID から作る。名前を変えても変わらない（変わると、実環境のリソースが作り直しになる）
        let mut used = HashSet::new();
        for n in &graph.nodes {
            cx.nodes.insert(&n.id, n);
            let Some(prefix) = parts::of(&n.kind).and_then(|p| p.prefix()) else {
                continue;
            };
            let tail = n.id.strip_prefix(&format!("{}-", n.kind)).unwrap_or(&n.id);
            let tail: String = tail.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
            let mut id = format!("{prefix}{tail}");
            while !used.insert(id.clone()) {
                id.push('x');
            }
            cx.ids.insert(&n.id, id);
        }
        cx
    }

    /// 部品の論理 ID。コードになる部品にだけ使う（ならない部品に使うと止まる）。
    pub fn lid(&self, node: &str) -> &str {
        &self.ids[node]
    }
    /// 部品の論理 ID。コードにならない部品（未対応、図の外）は `None`。
    pub fn lid_of(&self, node: &str) -> Option<&str> {
        self.ids.get(node).map(String::as_str)
    }
    /// 画面での呼び名。付けていなければ論理 ID、それもなければ部品の種類。
    pub fn title(&self, node: &str) -> &str {
        let n = self.nodes[node];
        if !n.title.trim().is_empty() {
            n.title.trim()
        } else {
            self.lid_of(node).unwrap_or(&n.kind)
        }
    }
    pub fn node(&self, id: &str) -> Option<&'a Node> {
        self.nodes.get(id).copied()
    }
    /// 図の部品（すべて。図の順）。
    pub fn nodes(&self) -> &'a [Node] {
        &self.graph.nodes
    }
    /// 図の線（すべて。コードにならない相手への線や、同じ向きの重複も入っている）。
    pub fn edges(&self) -> &'a [Edge] {
        &self.graph.edges
    }
    /// 入っている箱（すぐ外側の 1 つ）。
    pub fn parent_of(&self, n: &Node) -> Option<&'a Node> {
        n.parent.as_deref().and_then(|p| self.node(p))
    }
    /// 外側へたどって、最初に見つかるその種類の箱。
    pub fn box_of(&self, n: &Node, kind: &str) -> Option<&'a Node> {
        let mut at = self.parent_of(n);
        // 入力が壊れていて親が輪になっていても、止まるようにする
        for _ in 0..self.graph.nodes.len() {
            match at {
                Some(p) if p.kind == kind => return Some(p),
                Some(p) => at = self.parent_of(p),
                None => return None,
            }
        }
        None
    }
    pub fn vpc_of(&self, n: &Node) -> Option<&'a Node> {
        self.box_of(n, "vpc")
    }
    pub fn subnet_of(&self, n: &Node) -> Option<&'a Node> {
        self.box_of(n, "subnet")
    }
    /// 箱のすぐ内側にある部品（図の順）。
    pub fn children_of(&self, n: &Node) -> Vec<&'a Node> {
        let all = self.graph.nodes.iter();
        all.filter(|c| c.parent.as_deref() == Some(n.id.as_str()))
            .collect()
    }

    /// ほかの部品が、この部品を線で指してよいか（主なリソースがテンプレートに出るか）。
    /// 配信先のない Firehose のように、条件がそろうまで出ない部品がある。
    pub fn emits(&self, n: &Node) -> bool {
        self.lid_of(&n.id).is_some() && parts::of(&n.kind).is_some_and(|p| p.emits(self, n))
    }
    /// この部品に入る線（相手がコードになる部品のもの。同じ向きの重複は最初の 1 本）。
    pub fn lines_into(&self, n: &Node) -> Vec<&'a Edge> {
        self.lines(|e| e.target == n.id)
    }
    /// この部品から出る線（`lines_into` と同じ決まり）。
    pub fn lines_from(&self, n: &Node) -> Vec<&'a Edge> {
        self.lines(|e| e.source == n.id)
    }
    /// この部品につながる線の ID（入る線も出る線も。図の順）。お知らせの「関係する線」に使う。
    pub fn line_ids(&self, n: &Node) -> Vec<String> {
        let all = self.lines(|e| e.source == n.id || e.target == n.id);
        all.iter().map(|e| e.id.clone()).collect()
    }
    fn lines(&self, pick: impl Fn(&Edge) -> bool) -> Vec<&'a Edge> {
        let mut seen = HashSet::new();
        let coded =
            |e: &&Edge| self.lid_of(&e.source).is_some() && self.lid_of(&e.target).is_some();
        let all = self.graph.edges.iter().filter(coded);
        all.filter(|e| seen.insert((e.source.as_str(), e.target.as_str())))
            .filter(|e| pick(e))
            .collect()
    }

    /// 部品が持つロールの論理 ID（`role_id` の決まり）。
    pub fn role_of(&self, n: &Node) -> String {
        role_id(&n.kind, self.lid(&n.id))
    }
    /// この部品に届いた環境変数（循環するものを外したあと）。値には、もとの線の印が付いている。
    /// 処理の部品が、自分のリソースに入れる。
    pub fn envs(&self, n: &Node) -> Vec<(String, Val)> {
        let mine = self.envs.iter().filter(|v| v.func_node == n.id);
        mine.map(|v| (v.name.clone(), owned(&v.edge, v.value.clone())))
            .collect()
    }
    /// この部品に伝えられたこと（線の順）。
    pub fn facts(&self, n: &Node, key: &str) -> Vec<&Fact> {
        let all = self.facts.get(&n.id).into_iter().flatten();
        all.filter(|f| f.key == key).collect()
    }
    /// この部品のリソース側のポリシー。`Wire::allow` で足されたステートメントを、1 つのリソースにまとめる。
    /// 足されていなければ `None`。`attach` は、ポリシーを付ける先の欄の名前（`Queues` など。`Bucket` だけは 1 つ）。
    ///
    /// キュー・バケット・トピックのポリシーは 1 つしか持てず、線ごとに出すと、あとのものが前を上書きする。
    pub fn resource_policy(
        &self,
        n: &Node,
        typ: &'static str,
        attach: &str,
        comment: &str,
    ) -> Option<Resource> {
        let facts = self.facts(n, POLICY);
        if facts.is_empty() {
            return None;
        }
        let id = self.lid(&n.id);
        // 中身が同じステートメントは 1 つにし、もとになった線の印をすべて付ける
        let mut groups: Vec<(&Val, Vec<&str>)> = Vec::new();
        for f in &facts {
            match groups.iter_mut().find(|(v, _)| *v == &f.value) {
                Some((_, edges)) => edges.push(&f.edge),
                None => groups.push((&f.value, vec![&f.edge])),
            }
        }
        let fold = |(st, edges): (&Val, Vec<&str>)| {
            let st = st.clone();
            edges.into_iter().fold(st, |st, edge| owned(edge, st))
        };
        let statements = groups.into_iter().map(fold).collect();
        let target = if attach == "Bucket" {
            r(id)
        } else {
            list(vec![r(id)])
        };
        let props = map(vec![
            (attach, target),
            ("PolicyDocument", document(statements)),
        ]);
        let policy = resource_policy_id(id);
        let mut res = Resource::new(&policy, typ, Group::Permission, &n.id, comment, props);
        res.owners.extend(facts.iter().map(|f| f.edge.clone()));
        Some(res)
    }

    /// 「箱の中にあるが、VPC の設定はまだ出ない」のお知らせ。箱に入れられる処理の部品が使う。
    pub fn notice_boxed(&self, n: &Node, out: &mut Out) {
        if n.parent.is_none() {
            return;
        }
        let title = self.title(&n.id);
        out.notice(
            "pending",
            if self.en {
                format!(
                    "\"{title}\" is inside a box, but its VPC settings are not in the code yet."
                )
            } else {
                format!("「{title}」は箱の中にありますが、VPC の設定はまだコードに出ません。")
            },
            vec![n.id.clone()],
        );
    }

    /// 部品そのもののリソース。論理 ID は部品のもの、コメントは呼び名になる。
    pub fn part(&self, n: &Node, typ: &'static str, props: Val) -> Resource {
        let (id, title) = (self.lid(&n.id), self.title(&n.id));
        Resource::new(id, typ, Group::Part, &n.id, title, props)
    }
}

/// 1 本の線。
pub struct Wire<'a> {
    pub edge: &'a Edge,
    pub src: &'a Node,
    pub dst: &'a Node,
    /// source の論理 ID。
    pub a: String,
    /// target の論理 ID。
    pub z: String,
    /// 「source の呼び名 → target の呼び名」。線から出るリソースのコメントにする。
    pub comment: String,
    /// 線の「何をするか」に、読むことが入っているか。
    pub read: bool,
    pub write: bool,
    /// source から、target と同じ種類の相手へ、ほかにも線が出ているか。
    many: bool,
}

impl<'a> Wire<'a> {
    pub(crate) fn new(cx: &Ctx<'a>, edge: &'a Edge, many: bool) -> Self {
        let access = edge.access.as_deref().unwrap_or("both");
        Wire {
            edge,
            src: cx.nodes[edge.source.as_str()],
            dst: cx.nodes[edge.target.as_str()],
            a: cx.lid(&edge.source).to_string(),
            z: cx.lid(&edge.target).to_string(),
            comment: format!("{} → {}", cx.title(&edge.source), cx.title(&edge.target)),
            read: access != "write",
            write: access != "read",
            many,
        }
    }

    /// `read`・`write` のうち、この線が指しているもの。
    pub fn verbs(&self) -> Vec<&'static str> {
        let mut verbs = Vec::new();
        if self.read {
            verbs.push("read");
        }
        if self.write {
            verbs.push("write");
        }
        verbs
    }

    /// 線から出るリソースの論理 ID（`{source}To{target}{suffix}`）。
    pub fn id(&self, suffix: &str) -> String {
        format!("{}To{}{suffix}", self.a, self.z)
    }

    /// 線から出るリソース。論理 ID は `id(suffix)`、コメントは `comment` になる。
    pub fn resource(&self, suffix: &str, typ: &'static str, group: Group, props: Val) -> Resource {
        let id = self.id(suffix);
        Resource::new(&id, typ, group, &self.edge.id, &self.comment, props)
    }

    /// `n` の反対側の部品。
    fn other(&self, n: &Node) -> &'a Node {
        if n.id == self.src.id {
            self.dst
        } else {
            self.src
        }
    }

    fn lid(&self, n: &Node) -> &str {
        if n.id == self.src.id {
            &self.a
        } else {
            &self.z
        }
    }

    /// 処理の部品 `who` のロールに、ポリシーを付ける。「誰が・何に・何をできるか」も記録する。
    /// 返すのはポリシーの論理 ID（`DependsOn` に使う）。
    pub fn policy(
        &self,
        out: &mut Out,
        who: &Node,
        verbs: Vec<&'static str>,
        statements: Vec<Val>,
    ) -> String {
        let mut actions = Vec::new();
        collect_actions(&statements, &mut actions);
        let role = role_id(&who.kind, self.lid(who));
        let props = map(vec![
            ("PolicyName", s(&self.id(""))),
            ("Roles", list(vec![r(&role)])),
            ("PolicyDocument", document(statements)),
        ]);
        let res = self.resource("Policy", "AWS::IAM::Policy", Group::Permission, props);
        let id = res.id.clone();
        out.add(res);
        out.permissions.push(Permission {
            edge: self.edge.id.clone(),
            who: who.id.clone(),
            what: self.other(who).id.clone(),
            verbs,
            actions,
            resource: id.clone(),
        });
        id
    }

    /// ロール以外（リソース側のポリシー、呼び出し許可など）で許したことを記録する。
    /// `resource` は、その権限を書いているリソースの論理 ID。
    pub fn permit(
        &self,
        out: &mut Out,
        who: &Node,
        verbs: Vec<&'static str>,
        actions: &[&str],
        resource: &str,
    ) {
        out.permissions.push(Permission {
            edge: self.edge.id.clone(),
            who: who.id.clone(),
            what: self.other(who).id.clone(),
            verbs,
            actions: actions.iter().map(|a| a.to_string()).collect(),
            resource: resource.to_string(),
        });
    }

    /// 部品 `on`（この線のどちらかの端）のリソース側のポリシーに、ステートメントを足す。
    /// ポリシーは `on` のファイルが `cx.resource_policy` で 1 つにまとめて出す。
    /// `who` は許される側の部品。返すのはポリシーの論理 ID（`DependsOn` に使う）。
    pub fn allow(
        &self,
        out: &mut Out,
        on: &Node,
        who: &Node,
        verbs: Vec<&'static str>,
        actions: &[&str],
        statement: Val,
    ) -> String {
        let id = resource_policy_id(self.lid(on));
        self.tell(out, on, POLICY, statement, vec![]);
        self.permit(out, who, verbs, actions, &id);
        id
    }

    /// source（処理の部品）に、target の場所を指す環境変数を足す。
    /// 同じ種類の相手が複数あるときは、名前に相手の論理 ID が付く。循環するものは、あとで外れる。
    pub fn env(&self, out: &mut Out, base: &str, value: Val) {
        let name = if self.many {
            format!("{base}_{}", self.z.to_uppercase())
        } else {
            base.to_string()
        };
        out.envs.push(EnvVar {
            func: env_holder_id(&self.src.kind, &self.a),
            name,
            target: self.z.clone(),
            value,
            edge: self.edge.id.clone(),
            func_node: self.src.id.clone(),
            target_node: self.dst.id.clone(),
        });
    }

    /// 部品 `to`（この線のどちらかの端）に伝える。`to` のファイルが `cx.facts(n, key)` で読む。
    pub fn tell(
        &self,
        out: &mut Out,
        to: &Node,
        key: &'static str,
        value: Val,
        depends_on: Vec<String>,
    ) {
        let other = self.other(to);
        out.facts.entry(to.id.clone()).or_default().push(Fact {
            key,
            edge: self.edge.id.clone(),
            other: self.lid(other).to_string(),
            other_node: other.id.clone(),
            value,
            depends_on,
        });
    }
}
