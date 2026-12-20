//! 図を整える（自動レイアウト）の性質を確かめる。

use engine::layout::{
    GAP_X, Input, Item, Link, PAD_BOTTOM, PAD_TOP, PAD_X, Placed, layout, layout_json,
};
use std::collections::HashMap;

fn piece(id: &str, parent: Option<&str>, x: f64, y: f64) -> Item {
    Item {
        id: id.into(),
        parent: parent.map(Into::into),
        x,
        y,
        w: 180.0,
        h: 72.0,
        ..Item::default()
    }
}

fn boxed(id: &str, parent: Option<&str>, x: f64, y: f64, min: (f64, f64)) -> Item {
    Item {
        id: id.into(),
        parent: parent.map(Into::into),
        is_box: true,
        x,
        y,
        w: 530.0,
        h: 370.0,
        min_w: min.0,
        min_h: min.1,
    }
}

fn link(s: &str, t: &str) -> Link {
    Link {
        source: s.into(),
        target: t.into(),
    }
}

fn by_id(out: &[Placed]) -> HashMap<&str, &Placed> {
    out.iter().map(|p| (p.id.as_str(), p)).collect()
}

/// 兄弟どうしが重ならず、子が親の箱の余白の内側に収まっていること
fn assert_tidy(input: &Input, out: &[Placed]) {
    let at = by_id(out);
    let parent: HashMap<&str, Option<&str>> = input
        .nodes
        .iter()
        .map(|n| (n.id.as_str(), n.parent.as_deref()))
        .collect();
    for a in out {
        for b in out {
            if a.id >= b.id || parent[a.id.as_str()] != parent[b.id.as_str()] {
                continue;
            }
            let apart = a.x + a.w + 12.0 <= b.x
                || b.x + b.w + 12.0 <= a.x
                || a.y + a.h + 12.0 <= b.y
                || b.y + b.h + 12.0 <= a.y;
            assert!(apart, "{} と {} が重なる: {a:?} {b:?}", a.id, b.id);
        }
        if let Some(p) = parent[a.id.as_str()].and_then(|p| at.get(p)) {
            assert!(
                a.x >= PAD_X - 0.5 && a.y >= PAD_TOP - 0.5,
                "{} が {} の左上にはみ出す",
                a.id,
                p.id
            );
            assert!(
                a.x + a.w <= p.w - PAD_X + 0.5 && a.y + a.h <= p.h - PAD_BOTTOM + 0.5,
                "{} が {} の右下にはみ出す: {a:?} {p:?}",
                a.id,
                p.id
            );
        }
    }
}

#[test]
fn chain_goes_left_to_right() {
    let input = Input {
        nodes: vec![
            piece("c", None, 0.0, 0.0),
            piece("a", None, 400.0, 300.0),
            piece("b", None, 100.0, 600.0),
        ],
        edges: vec![link("a", "b"), link("b", "c")],
        scope: None,
    };
    let out = layout(&input);
    assert_tidy(&input, &out);
    let at = by_id(&out);
    assert!(at["a"].x < at["b"].x && at["b"].x < at["c"].x);
    assert_eq!(at["a"].y, at["b"].y);
    assert_eq!(at["b"].x - at["a"].x, 180.0 + GAP_X);
    // 図の左上は、もとの左上から動かない
    assert_eq!(
        (at["c"].x.min(at["a"].x), at["a"].y.min(at["c"].y)),
        (0.0, 0.0)
    );
}

#[test]
fn boxes_fit_their_contents() {
    let input = Input {
        nodes: vec![
            boxed("vpc", None, 0.0, 0.0, (240.0, 160.0)),
            boxed("subnet", Some("vpc"), 20.0, 60.0, (200.0, 132.0)),
            piece("fn", Some("subnet"), 30.0, 50.0),
            piece("rds", Some("subnet"), 30.0, 200.0),
            piece("api", None, 700.0, 40.0),
            piece("table", None, 700.0, 300.0),
        ],
        edges: vec![link("api", "fn"), link("fn", "rds"), link("fn", "table")],
        scope: None,
    };
    let out = layout(&input);
    assert_tidy(&input, &out);
    let at = by_id(&out);
    // 入口 → VPC（の中の関数）→ 表の順に、左から並ぶ
    assert!(at["api"].x + at["api"].w <= at["vpc"].x);
    assert!(at["vpc"].x + at["vpc"].w <= at["table"].x);
    // 箱の中でも、線の向きに並ぶ
    assert!(at["fn"].x < at["rds"].x);
    // サブネットは中身にぴったり：2 つの部品と、そのあいだと、余白
    assert_eq!(at["subnet"].w, PAD_X * 2.0 + 180.0 * 2.0 + GAP_X);
    assert_eq!(at["subnet"].h, PAD_TOP + 72.0 + PAD_BOTTOM);
}

#[test]
fn cycles_and_broken_input_do_not_hang() {
    let input = Input {
        nodes: vec![
            piece("a", None, 0.0, 0.0),
            piece("b", None, 0.0, 100.0),
            piece("c", None, 0.0, 200.0),
            // 親をたどると輪になる、壊れた入力
            Item {
                parent: Some("y".into()),
                ..boxed("x", None, 0.0, 0.0, (0.0, 0.0))
            },
            Item {
                parent: Some("x".into()),
                ..boxed("y", None, 0.0, 0.0, (0.0, 0.0))
            },
        ],
        edges: vec![
            link("a", "b"),
            link("b", "c"),
            link("c", "a"),
            link("a", "nope"),
        ],
        scope: None,
    };
    let out = layout(&input);
    assert_eq!(out.len(), 5);
    assert_eq!(layout_json("not json"), "[]");
    assert_eq!(layout_json("{}"), "[]");
}

#[test]
fn loose_parts_go_below() {
    let input = Input {
        nodes: vec![
            piece("note", None, 0.0, 0.0),
            piece("a", None, 300.0, 0.0),
            piece("b", None, 600.0, 0.0),
            piece("lone", None, 900.0, 0.0),
        ],
        edges: vec![link("a", "b")],
        scope: None,
    };
    let out = layout(&input);
    assert_tidy(&input, &out);
    let at = by_id(&out);
    let bottom = at["a"].y + at["a"].h;
    assert!(at["note"].y > bottom && at["lone"].y > bottom);
}

#[test]
fn scope_only_touches_that_box() {
    let input = Input {
        nodes: vec![
            boxed("vpc", None, 100.0, 100.0, (240.0, 160.0)),
            piece("in1", Some("vpc"), 300.0, 300.0),
            piece("in2", Some("vpc"), 20.0, 50.0),
            piece("out", None, 900.0, 900.0),
        ],
        edges: vec![link("in2", "in1")],
        scope: Some("vpc".into()),
    };
    let out = layout(&input);
    assert_tidy(&input, &out);
    let at = by_id(&out);
    assert!(!at.contains_key("out"));
    assert_eq!((at["vpc"].x, at["vpc"].y), (100.0, 100.0));
    assert_eq!((at["in2"].x, at["in2"].y), (PAD_X, PAD_TOP));
}

#[test]
fn scoped_subnet_stays_inside_its_vpc() {
    let mut vpc = boxed("vpc", None, 0.0, 0.0, (240.0, 160.0));
    vpc.w = 600.0;
    let mut sub = boxed("sub", Some("vpc"), PAD_X, PAD_TOP, (200.0, 120.0));
    sub.w = 560.0;
    let input = Input {
        nodes: vec![
            vpc,
            sub,
            piece("a", Some("sub"), 20.0, 50.0),
            piece("b", Some("sub"), 220.0, 50.0),
            piece("c", Some("sub"), 20.0, 150.0),
            piece("d", Some("sub"), 220.0, 150.0),
        ],
        edges: vec![link("a", "b"), link("b", "c"), link("c", "d")],
        scope: Some("sub".into()),
    };
    let out = layout(&input);
    let at = by_id(&out);
    let (vpc, sub) = (&at["vpc"], &at["sub"]);
    assert_eq!((vpc.x, vpc.y), (0.0, 0.0));
    assert!(sub.w > 560.0, "the subnet grows to fit a→b→c→d");
    assert!(sub.x + sub.w + PAD_X <= vpc.w);
    assert!(sub.y + sub.h + PAD_BOTTOM <= vpc.h);
}

#[test]
fn empty_box_keeps_its_size() {
    let input = Input {
        nodes: vec![boxed("vpc", None, 0.0, 0.0, (240.0, 160.0))],
        edges: vec![],
        scope: None,
    };
    let out = layout(&input);
    assert_eq!((out[0].w, out[0].h), (530.0, 370.0));
}

/// 小さな乱数（外部の crate を使わない）
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n
    }
}

#[test]
fn large_random_diagrams_stay_tidy() {
    for seed in 0..20 {
        let mut r = Lcg(seed);
        let mut nodes = Vec::new();
        let mut boxes: Vec<String> = Vec::new();
        for i in 0..6 {
            let parent = if i > 1 && r.next(2) == 0 {
                Some(boxes[r.next(boxes.len())].as_str())
            } else {
                None
            };
            let b = boxed(
                &format!("box{i}"),
                parent,
                r.next(900) as f64,
                r.next(900) as f64,
                (200.0, 132.0),
            );
            boxes.push(b.id.clone());
            nodes.push(b);
        }
        for i in 0..200 {
            let parent = if r.next(3) == 0 {
                Some(boxes[r.next(boxes.len())].as_str())
            } else {
                None
            };
            let mut p = piece(
                &format!("p{i}"),
                parent,
                r.next(2000) as f64,
                r.next(2000) as f64,
            );
            p.h = [72.0, 113.0, 153.0][r.next(3)];
            nodes.push(p);
        }
        let edges = (0..240)
            .map(|_| link(&format!("p{}", r.next(200)), &format!("p{}", r.next(200))))
            .collect();
        let input = Input {
            nodes,
            edges,
            scope: None,
        };
        let out = layout(&input);
        assert_eq!(out.len(), 206);
        assert_tidy(&input, &out);
        assert_eq!(out, layout(&input), "同じ入力なら同じ結果");
    }
}
