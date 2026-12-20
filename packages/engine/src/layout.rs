//! 図を整える（自動レイアウト）。
//!
//! 線の向きに沿って、左から右へ層（列）に分けて並べる。箱（VPC・サブネット）は内側から順に並べ、
//! 箱の大きさを中身に合わせる。線のない部品は、つながっている部品の下にまとめて置く。
//! 座標は、画面と同じく親の箱からの相対位置で返す。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 列と列のあいだ
pub const GAP_X: f64 = 72.0;
/// 同じ列で、上下に並ぶ部品のあいだ
pub const GAP_Y: f64 = 36.0;
/// 箱の中の余白（部品を箱に落としたときの置き場所と同じ）
pub const PAD_X: f64 = 16.0;
pub const PAD_TOP: f64 = 44.0;
pub const PAD_BOTTOM: f64 = 16.0;
/// 交差を減らす並べ替えの回数
const SWEEPS: usize = 6;

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Input {
    pub nodes: Vec<Item>,
    pub edges: Vec<Link>,
    /// 箱の id を渡すと、その箱の中だけを整える（箱の位置は変えない。はみ出すなら外の箱を広げる）
    pub scope: Option<String>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub parent: Option<String>,
    #[serde(rename = "box")]
    pub is_box: bool,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// 箱をこれより小さくしない
    pub min_w: f64,
    pub min_h: f64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Link {
    pub source: String,
    pub target: String,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Placed {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

struct Ctx<'a> {
    items: &'a [Item],
    parent: Vec<Option<usize>>,
    children: HashMap<Option<usize>, Vec<usize>>,
    edges: Vec<(usize, usize)>,
    pos: Vec<(f64, f64)>,
    size: Vec<(f64, f64)>,
}

/// 整えたあとの位置と大きさ。整えた範囲の部品だけを返す。
pub fn layout(input: &Input) -> Vec<Placed> {
    let items = &input.nodes;
    let index: HashMap<&str, usize> = items
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();
    let mut parent: Vec<Option<usize>> = items
        .iter()
        .map(|n| n.parent.as_deref().and_then(|p| index.get(p).copied()))
        .collect();
    // 親をたどって輪になる壊れた入力は、輪の入口を外に出す
    for i in 0..items.len() {
        let mut cur = parent[i];
        let mut steps = 0;
        while let Some(p) = cur {
            steps += 1;
            if p == i || steps > items.len() {
                parent[i] = None;
                break;
            }
            cur = parent[p];
        }
    }
    let mut children: HashMap<Option<usize>, Vec<usize>> = HashMap::new();
    for (i, p) in parent.iter().enumerate() {
        children.entry(*p).or_default().push(i);
    }
    let edges = input
        .edges
        .iter()
        .filter_map(|e| {
            Some((
                *index.get(e.source.as_str())?,
                *index.get(e.target.as_str())?,
            ))
        })
        .collect();
    let mut cx = Ctx {
        items,
        parent,
        children,
        edges,
        pos: items.iter().map(|n| (n.x, n.y)).collect(),
        size: items.iter().map(|n| (n.w, n.h)).collect(),
    };

    let scope = input
        .scope
        .as_deref()
        .and_then(|s| index.get(s).copied())
        .filter(|&s| items[s].is_box);
    match scope {
        Some(s) => {
            cx.fit_box(s);
            let mut out = Vec::new();
            cx.collect(s, &mut out);
            // 中が広がって外の箱からはみ出すなら、外の箱を広げる（狭めはしない）
            let mut up = cx.parent[s];
            while let Some(a) = up {
                cx.grow_to_fit(a);
                out.push(cx.placed(a));
                up = cx.parent[a];
            }
            out
        }
        None => {
            let kids = cx.kids(None);
            let origin = kids.iter().fold(None, |acc: Option<(f64, f64)>, &k| {
                let (x, y) = cx.pos[k];
                Some(acc.map_or((x, y), |(ax, ay)| (ax.min(x), ay.min(y))))
            });
            let (ox, oy) = origin.unwrap_or((0.0, 0.0));
            cx.arrange(None, (ox, oy));
            (0..items.len()).map(|i| cx.placed(i)).collect()
        }
    }
}

/// JSON で受け取り、JSON で返す。読めない入力には、空の配列を返す。
pub fn layout_json(input: &str) -> String {
    let input: Input = serde_json::from_str(input).unwrap_or_default();
    serde_json::to_string(&layout(&input)).unwrap_or_else(|_| "[]".into())
}

impl Ctx<'_> {
    /// 子を、いまの位置の上から順（同じ高さなら左から）に並べたもの。並べ方の初期値にする
    fn kids(&self, of: Option<usize>) -> Vec<usize> {
        let mut kids = self.children.get(&of).cloned().unwrap_or_default();
        kids.sort_by(|&a, &b| {
            let (pa, pb) = (self.pos[a], self.pos[b]);
            pa.1.total_cmp(&pb.1)
                .then(pa.0.total_cmp(&pb.0))
                .then(self.items[a].id.cmp(&self.items[b].id))
        });
        kids
    }

    fn placed(&self, i: usize) -> Placed {
        Placed {
            id: self.items[i].id.clone(),
            x: self.pos[i].0.round(),
            y: self.pos[i].1.round(),
            w: self.size[i].0.round(),
            h: self.size[i].1.round(),
        }
    }

    fn collect(&self, i: usize, out: &mut Vec<Placed>) {
        out.push(self.placed(i));
        for &k in self
            .children
            .get(&Some(i))
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            self.collect(k, out);
        }
    }

    /// 箱の中を並べ、箱の大きさを中身に合わせる。中が空の箱は大きさを変えない
    fn fit_box(&mut self, b: usize) {
        let (cw, ch) = self.arrange(Some(b), (PAD_X, PAD_TOP));
        let it = &self.items[b];
        if self.children.get(&Some(b)).is_some_and(|k| !k.is_empty()) {
            self.size[b] = (
                (cw + 2.0 * PAD_X).max(it.min_w),
                (ch + PAD_TOP + PAD_BOTTOM).max(it.min_h),
            );
        } else {
            self.size[b] = (self.size[b].0.max(it.min_w), self.size[b].1.max(it.min_h));
        }
    }

    /// 箱を、直下の中身が余白ごと収まるまで広げる。位置と、いまより小さくはしない
    fn grow_to_fit(&mut self, b: usize) {
        let (mut w, mut h) = self.size[b];
        for &k in self
            .children
            .get(&Some(b))
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            w = w.max(self.pos[k].0 + self.size[k].0 + PAD_X);
            h = h.max(self.pos[k].1 + self.size[k].1 + PAD_BOTTOM);
        }
        self.size[b] = (w, h);
    }

    /// その部品の祖先のうち、`level` の直下にあるもの（`level` の外なら None）
    fn lift(&self, mut i: usize, level: Option<usize>) -> Option<usize> {
        for _ in 0..=self.items.len() {
            if self.parent[i] == level {
                return Some(i);
            }
            i = self.parent[i]?;
        }
        None
    }

    /// `of` の直下を並べ、`at` を左上として位置を決める。中身の幅と高さを返す
    fn arrange(&mut self, of: Option<usize>, at: (f64, f64)) -> (f64, f64) {
        let kids = self.kids(of);
        for &k in &kids {
            if self.items[k].is_box {
                self.fit_box(k);
            }
        }
        let n = kids.len();
        if n == 0 {
            return (0.0, 0.0);
        }
        let local: HashMap<usize, usize> = kids.iter().enumerate().map(|(l, &k)| (k, l)).collect();

        // 線を、この階層の部品どうしの線に持ち上げる（箱の中の部品からの線は、箱からの線とみなす）
        let mut succ = vec![Vec::new(); n];
        for &(s, t) in &self.edges {
            let (Some(a), Some(b)) = (self.lift(s, of), self.lift(t, of)) else {
                continue;
            };
            let (a, b) = (local[&a], local[&b]);
            if a != b && !succ[a].contains(&b) {
                succ[a].push(b);
            }
        }
        let succ = acyclic(&succ);
        let mut pred = vec![Vec::new(); n];
        for (a, ss) in succ.iter().enumerate() {
            for &b in ss {
                pred[b].push(a);
            }
        }
        let linked: Vec<bool> = (0..n)
            .map(|v| !succ[v].is_empty() || !pred[v].is_empty())
            .collect();

        // 位置の計算は、この階層の中の座標（左上が 0, 0）で行う
        let mut rel: Vec<(f64, f64)> = vec![(0.0, 0.0); n];
        let sizes: Vec<(f64, f64)> = kids.iter().map(|&k| self.size[k]).collect();

        let heights: Vec<f64> = sizes.iter().map(|s| s.1).collect();
        let layers = layer_order(&succ, &pred, &linked, &heights);
        let (mut width, mut height) = (0.0_f64, 0.0_f64);
        if !layers.is_empty() {
            let col_w: Vec<f64> = layers
                .iter()
                .map(|l| l.iter().map(|&v| sizes[v].0).fold(0.0, f64::max))
                .collect();
            let col_h: Vec<f64> = layers
                .iter()
                .map(|l| {
                    l.iter().map(|&v| sizes[v].1).sum::<f64>() + GAP_Y * (l.len() as f64 - 1.0)
                })
                .collect();
            height = col_h.iter().copied().fold(0.0, f64::max);
            let mut x = 0.0;
            for (li, l) in layers.iter().enumerate() {
                let mut y = (height - col_h[li]) / 2.0;
                for &v in l {
                    rel[v] = (x + (col_w[li] - sizes[v].0) / 2.0, y);
                    y += sizes[v].1 + GAP_Y;
                }
                x += col_w[li] + GAP_X;
            }
            width = x - GAP_X;
        }

        // 線のない部品
        let loose: Vec<usize> = (0..n).filter(|&v| !linked[v]).collect();
        if !loose.is_empty() {
            if layers.is_empty() {
                // 縦に積んだ列を、左から並べる。箱の中は縦長に、図の一番外は正方形に近く
                let rows = if of.is_some() {
                    4
                } else {
                    (loose.len() as f64).sqrt().ceil() as usize
                };
                let mut x = 0.0;
                for col in loose.chunks(rows.max(1)) {
                    let w = col.iter().map(|&v| sizes[v].0).fold(0.0, f64::max);
                    let mut y = 0.0;
                    for &v in col {
                        rel[v] = (x + (w - sizes[v].0) / 2.0, y);
                        y += sizes[v].1 + GAP_Y;
                        height = height.max(y - GAP_Y);
                    }
                    x += w + GAP_X;
                }
                width = x - GAP_X;
            } else {
                // つながっている部品の下に、同じ幅で折り返して並べる
                let limit = loose.iter().map(|&v| sizes[v].0).fold(width, f64::max);
                let top = height + GAP_Y * 1.5;
                let (mut x, mut y, mut row_h) = (0.0, top, 0.0_f64);
                for &v in &loose {
                    let (w, h) = sizes[v];
                    if x > 0.0 && x + w > limit {
                        x = 0.0;
                        y += row_h + GAP_Y;
                        row_h = 0.0;
                    }
                    rel[v] = (x, y);
                    x += w + GAP_X;
                    row_h = row_h.max(h);
                    width = width.max(x - GAP_X);
                }
                height = y + row_h;
            }
        }

        for (l, &k) in kids.iter().enumerate() {
            self.pos[k] = (at.0 + rel[l].0, at.1 + rel[l].1);
        }
        (width, height)
    }
}

/// 輪になっている線を、深さ優先でたどって見つけた戻りの線だけ向きを逆にして、輪をなくす
fn acyclic(succ: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let n = succ.len();
    let mut out = vec![Vec::new(); n];
    // 0：まだ、1：たどっている途中、2：済み
    let mut state = vec![0u8; n];
    for start in 0..n {
        if state[start] != 0 {
            continue;
        }
        let mut stack = vec![(start, 0usize)];
        state[start] = 1;
        while let Some(top) = stack.last_mut() {
            let v = top.0;
            if let Some(&w) = succ[v].get(top.1) {
                top.1 += 1;
                match state[w] {
                    0 => {
                        out[v].push(w);
                        state[w] = 1;
                        stack.push((w, 0));
                    }
                    1 => {
                        if !out[w].contains(&v) {
                            out[w].push(v);
                        }
                    }
                    _ => {
                        if !out[v].contains(&w) {
                            out[v].push(w);
                        }
                    }
                }
            } else {
                state[v] = 2;
                stack.pop();
            }
        }
    }
    out
}

/// 層（列）に分け、各列の中の順番を決める。返すのは列ごとの部品（線のある部品だけ）
fn layer_order(
    succ: &[Vec<usize>],
    pred: &[Vec<usize>],
    linked: &[bool],
    heights: &[f64],
) -> Vec<Vec<usize>> {
    let n = succ.len();
    // 入ってくる線のない部品から順に、いちばん長い道のりで層を決める
    let mut indeg: Vec<usize> = pred.iter().map(Vec::len).collect();
    let mut queue: Vec<usize> = (0..n).filter(|&v| linked[v] && indeg[v] == 0).collect();
    let mut topo = Vec::with_capacity(n);
    let mut layer = vec![0usize; n];
    let mut head = 0;
    while head < queue.len() {
        let v = queue[head];
        head += 1;
        topo.push(v);
        for &w in &succ[v] {
            layer[w] = layer[w].max(layer[v] + 1);
            indeg[w] -= 1;
            if indeg[w] == 0 {
                queue.push(w);
            }
        }
    }
    // 出ていくだけの部品は、相手のすぐ左に寄せる（長い線を減らす）
    for &v in topo.iter().rev() {
        if pred[v].is_empty()
            && let Some(m) = succ[v].iter().map(|&w| layer[w]).min()
        {
            layer[v] = m.saturating_sub(1).max(layer[v]);
        }
    }
    let depth = topo.iter().map(|&v| layer[v] + 1).max().unwrap_or(0);
    let mut layers: Vec<Vec<usize>> = vec![Vec::new(); depth];
    // topo は元の並び（上から順）をなるべく保っているので、そのまま入れれば初期の順番になる
    let mut by_input: Vec<usize> = topo.clone();
    by_input.sort_unstable();
    for v in by_input {
        layers[layer[v]].push(v);
    }

    // つながる相手の高さ（中心）の平均に合わせて並べ替え、線の交差を減らす。
    // 高さは、列を上下の中央にそろえたときの実際の位置で比べる（離れた列の相手とも比べられるように）
    let col_h: Vec<f64> = layers
        .iter()
        .map(|l| l.iter().map(|&v| heights[v]).sum::<f64>() + GAP_Y * (l.len() as f64 - 1.0))
        .collect();
    let tallest = col_h.iter().copied().fold(0.0, f64::max);
    let mut mid = vec![0.0_f64; n];
    let place = |li: usize, l: &[usize], mid: &mut [f64]| {
        let mut y = (tallest - col_h[li]) / 2.0;
        for &v in l {
            mid[v] = y + heights[v] / 2.0;
            y += heights[v] + GAP_Y;
        }
    };
    for (li, l) in layers.iter().enumerate() {
        place(li, l, &mut mid);
    }
    for sweep in 0..SWEEPS {
        let down = sweep % 2 == 0;
        let order: Vec<usize> = if down {
            (1..depth).collect()
        } else {
            (0..depth.saturating_sub(1)).rev().collect()
        };
        for li in order {
            let keys: HashMap<usize, f64> = layers[li]
                .iter()
                .map(|&v| {
                    let near = if down { &pred[v] } else { &succ[v] };
                    let key = if near.is_empty() {
                        mid[v]
                    } else {
                        near.iter().map(|&u| mid[u]).sum::<f64>() / near.len() as f64
                    };
                    (v, key)
                })
                .collect();
            layers[li].sort_by(|a, b| {
                keys[a]
                    .total_cmp(&keys[b])
                    .then(mid[*a].total_cmp(&mid[*b]))
            });
            place(li, &layers[li], &mut mid);
        }
    }
    layers
}
