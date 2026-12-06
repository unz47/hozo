//! 図（部品・線）を、リソースの一覧にする。
//!
//! ここにあるのは段取りだけ。部品ごとの決まり（部品が何のリソースになるか、線が何を足すか）は
//! `parts/` に、そこから使う共通の道具は `wire` にある。

use std::collections::{HashMap, HashSet};

use crate::ir::{Resource, Val};
use crate::model::{Edge, Graph, Node, Notice, Permission};
use crate::parts;
use crate::wire::{Ctx, EnvVar, Out, Wire, is_compute};

/// コードにならないもの（AWS の外にいるもの、メモ）。
const SILENT: [&str; 4] = ["user", "device", "external", "note"];

#[derive(Default)]
pub struct Built {
    pub params: Vec<(String, Val)>,
    pub resources: Vec<Resource>,
    pub permissions: Vec<Permission>,
    pub notices: Vec<Notice>,
}

pub fn build(g: &Graph) -> Built {
    // 論理 ID を振る
    let mut cx = Ctx::new(g);
    let en = cx.en;
    let mut out = Out::default();

    // まだコードに出ない部品
    let pending: Vec<&Node> = g
        .nodes
        .iter()
        .filter(|n| cx.lid_of(&n.id).is_none() && !SILENT.contains(&n.kind.as_str()))
        .collect();
    if !pending.is_empty() {
        let names: Vec<&str> = pending.iter().map(|n| cx.title(&n.id)).collect();
        out.notice(
            "pending",
            names.join(if en { ", " } else { "、" }),
            pending.iter().map(|n| n.id.clone()).collect(),
        );
    }

    // 両端がコードになる線だけを扱う。同じ向きの重複は 1 本にまとめる
    let mut seen = HashSet::new();
    let edges: Vec<&Edge> = g
        .edges
        .iter()
        .filter(|e| cx.lid_of(&e.source).is_some() && cx.lid_of(&e.target).is_some())
        .filter(|e| seen.insert((e.source.as_str(), e.target.as_str())))
        .collect();

    // 1 つの処理の部品から同じ種類の相手へ複数つなぐと、環境変数の名前がぶつかる。そのときは相手の ID を付ける
    let kind = |id: &str| cx.node(id).map_or("", |n| n.kind.as_str());
    let mut fan: HashMap<(&str, &str), usize> = HashMap::new();
    for e in &edges {
        if is_compute(kind(&e.source)) {
            *fan.entry((e.source.as_str(), kind(&e.target))).or_default() += 1;
        }
    }

    // 線。source が処理の部品なら target 側のファイル、それ以外は source 側のファイルが処理する。
    // どちらも処理しない線は、何も出ない。
    // target がテンプレートに出ない線は回さない（存在しないリソースを指さないようにする。
    // 理由のお知らせは、target の部品が出す）。source が出ないときは、source のファイルが自分で確かめる
    for (i, e) in edges.iter().enumerate() {
        let many = fan.get(&(e.source.as_str(), kind(&e.target))).copied() > Some(1);
        let w = Wire::new(&cx, e, many);
        if !cx.emits(w.dst) {
            continue;
        }
        // 処理の部品が出ないとき（サブネットの外に置かれたコンテナなど）は、ロールもないので、線も出さない。
        // 理由のお知らせは、source の部品が出す
        if is_compute(&w.src.kind) && !cx.emits(w.src) {
            continue;
        }
        // 権限の並び：ロール（部品の順）が先、そのあと線の順
        out.order = g.nodes.len() + i;
        if is_compute(&w.src.kind) {
            if let Some(part) = parts::of(&w.dst.kind) {
                part.incoming(&cx, &w, &mut out);
            }
        } else if let Some(part) = parts::of(&w.src.kind) {
            part.outgoing(&cx, &w, &mut out);
        }
    }
    cx.facts = std::mem::take(&mut out.facts);

    // 部品そのもの（処理の部品は、環境変数が決まってから作る）
    emit(&cx, g, &mut out, false);

    // 環境変数：足すとお互いを待ちあう（循環する）ものは外す
    let mut needs: HashMap<String, Vec<String>> = HashMap::new();
    // 処理の部品が何を待つかは、環境変数なしで試しに出して調べる
    let mut dry = Out::default();
    emit(&cx, g, &mut dry, true);
    for res in out.resources.iter().chain(&dry.resources) {
        needs.entry(res.id.clone()).or_default().extend(res.deps());
    }
    let mut kept: Vec<EnvVar> = Vec::new();
    for v in std::mem::take(&mut out.envs) {
        if reaches(&needs, &v.target, &v.func) {
            let (func, target) = (cx.title(&v.func_node), cx.title(&v.target_node));
            out.notice(
                "adjusted",
                if en {
                    format!(
                        "Did not add the environment variable {} (where \"{target}\" is) to \"{func}\". With it, the two would wait for each other and neither could be created.",
                        v.name
                    )
                } else {
                    format!(
                        "「{func}」に、環境変数 {}（「{target}」の場所）は足していません。足すと、お互いの完成を待ちあって作れなくなるためです。",
                        v.name
                    )
                },
                vec![v.edge.clone()],
            );
        } else {
            needs
                .entry(v.func.clone())
                .or_default()
                .push(v.target.clone());
            kept.push(v);
        }
    }
    cx.envs = kept;

    emit(&cx, g, &mut out, true);

    // 詳細設計：部品の詳細に書いた CloudFormation のプロパティを、主なリソースに重ねる
    crate::overrides::apply(&cx, &g.nodes, &mut out);

    // お知らせの並び：まだコードに出ないものが先、そのあと補ったこと（それぞれ、出た順）
    out.notices.sort_by_key(|n| n.kind != "pending");
    Built {
        params: out.params,
        resources: out.resources,
        permissions: out.permissions,
        notices: out.notices,
    }
}

/// 部品のリソースを、図の順に出す。`compute` で、処理の部品か、それ以外かを選ぶ。
fn emit(cx: &Ctx, g: &Graph, out: &mut Out, compute: bool) {
    for (i, n) in g.nodes.iter().enumerate() {
        if cx.lid_of(&n.id).is_none() || is_compute(&n.kind) != compute {
            continue;
        }
        if let Some(part) = parts::of(&n.kind) {
            out.order = i;
            part.emit(cx, n, out);
        }
    }
}

/// `from` が（直接または間接に）`to` を必要としているか。
fn reaches(needs: &HashMap<String, Vec<String>>, from: &str, to: &str) -> bool {
    let mut stack = vec![from];
    let mut seen = HashSet::new();
    while let Some(at) = stack.pop() {
        if at == to {
            return true;
        }
        if !seen.insert(at) {
            continue;
        }
        if let Some(next) = needs.get(at) {
            stack.extend(next.iter().map(String::as_str));
        }
    }
    false
}

/// 待ちあい（循環）が残っていないか。残っていれば、その中の論理 ID を返す。
pub fn cycle(resources: &[Resource]) -> Option<String> {
    let needs: HashMap<String, Vec<String>> =
        resources.iter().map(|r| (r.id.clone(), r.deps())).collect();
    resources
        .iter()
        .find(|r| needs[&r.id].iter().any(|d| reaches(&needs, d, &r.id)))
        .map(|r| r.id.clone())
}

/// 存在しないものを指している参照を返す（`Ref`・`GetAtt`・`Sub` の中の `${…}`・`DependsOn`）。
/// 指してよいのは、テンプレートのリソースとパラメータ（と `AWS::` で始まる擬似パラメータ）。なければ空。
pub fn dangling(built: &Built) -> Vec<String> {
    let mut known: HashSet<&str> = built.resources.iter().map(|r| r.id.as_str()).collect();
    known.extend(built.params.iter().map(|(name, _)| name.as_str()));
    let mut found = Vec::new();
    for res in &built.resources {
        for dep in res.deps() {
            if !known.contains(dep.as_str()) {
                found.push(format!("{} → {dep}", res.id));
            }
        }
    }
    found
}

/// 2 回以上出ている論理 ID とパラメータの名前を返す。なければ空。
pub fn duplicates(built: &Built) -> Vec<String> {
    let mut seen = HashSet::new();
    let ids = built.resources.iter().map(|r| r.id.as_str());
    let names = built.params.iter().map(|(name, _)| name.as_str());
    let mut found: Vec<String> = Vec::new();
    for id in ids.chain(names) {
        if !seen.insert(id) && !found.iter().any(|f| f == id) {
            found.push(id.to_string());
        }
    }
    found
}
