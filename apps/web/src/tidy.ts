// 図を整える：位置はエンジン（packages/engine の layout）が決め、ここではばねで動かして見せる。
// 控えは動かす前に積むので、undo 1 回で整える前に戻る。

import { layoutOf, type Placed } from "./engine";
import { sizeOf } from "./geometry";
import { MIN_BOX } from "./parts";
import { type HNode, useStore } from "./store";
import { tuning } from "./tuning";

const st = () => useStore.getState();

interface Run {
  from: Map<string, Placed>;
  to: Map<string, Placed>;
  /** 部品ごとの出だしの遅れ（ms）。左上から順に動き出す */
  delay: Map<string, number>;
  start: number;
  raf: number;
}
let run: Run | null = null;

/** ばねの進み具合（0→1）。行きすぎずに止まる（臨界減衰） */
const spring = (t: number) => {
  if (t <= 0) return 0;
  const w = Math.sqrt(tuning.settle);
  return 1 - (1 + w * t) * Math.exp(-w * t);
};

function write(r: Run, at: (id: string) => number) {
  st().setNodes((ns) =>
    ns.map((n) => {
      const a = r.from.get(n.id);
      const b = r.to.get(n.id);
      if (!a || !b) return n;
      const k = at(n.id);
      const mix = (p: number, q: number) => p + (q - p) * k;
      return {
        ...n,
        position: { x: mix(a.x, b.x), y: mix(a.y, b.y) },
        width: mix(a.w, b.w),
        height: mix(a.h, b.h),
      };
    }),
  );
}

/** 動いている途中なら、行き先にすぐ置いて終わらせる（undo や次の操作の前に呼ぶ） */
export function finishTidy() {
  const r = run;
  if (!r) return;
  run = null;
  cancelAnimationFrame(r.raf);
  write(r, () => 1);
}

const rect = (n: HNode): Placed => ({ id: n.id, x: n.position.x, y: n.position.y, ...sizeOf(n) });

/**
 * 図を整える。箱の id を渡すと、その箱の中だけ。
 * 動かしたら true、もう整っていて何も変わらなければ false、エンジンの読みこみ前なら null。
 */
export function tidy(scope?: string): boolean | null {
  finishTidy();
  const { nodes, edges } = st();
  const placed = layoutOf({
    nodes: nodes.map((n) => {
      const box = n.type === "box" && (n.data.kind === "vpc" || n.data.kind === "subnet");
      const min = box ? MIN_BOX[n.data.kind as "vpc" | "subnet"] : { w: 0, h: 0 };
      return { ...rect(n), parent: n.parentId ?? null, box, minW: min.w, minH: min.h };
    }),
    edges: edges.map((e) => ({ source: e.source, target: e.target })),
    scope: scope ?? null,
  });
  if (!placed) return null;

  const from = new Map(nodes.map((n) => [n.id, rect(n)]));
  const moved = placed.filter((p) => {
    const a = from.get(p.id);
    return (
      a &&
      Math.max(Math.abs(a.x - p.x), Math.abs(a.y - p.y), Math.abs(a.w - p.w), Math.abs(a.h - p.h)) >
        0.5
    );
  });
  if (moved.length === 0) return false;

  const before = st().snap();
  useStore.setState((s) => ({ past: [...s.past, before], future: [] }));

  const to = new Map(placed.map((p) => [p.id, p]));
  // 行き先の左上から順に、少しずつずらして動き出す（全体で 0.18 秒まで）。
  // 位置は親の箱からの相対なので、箱をさかのぼって図の上の位置にしてから比べる
  const parent = new Map(nodes.map((n) => [n.id, n.parentId]));
  const reach = (id: string | undefined, depth = 0): number => {
    const p = id ? (to.get(id) ?? from.get(id)) : undefined;
    if (!id || !p || depth > nodes.length) return 0;
    return p.x + p.y + reach(parent.get(id), depth + 1);
  };
  const order = [...moved].sort((a, b) => reach(a.id) - reach(b.id));
  const delay = new Map(order.map((p, i) => [p.id, Math.min(i * 6, 180)]));
  const r: Run = { from, to, delay, start: performance.now(), raf: 0 };
  run = r;
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) {
    finishTidy();
    return true;
  }
  const frame = (now: number) => {
    if (run !== r) return;
    let done = true;
    write(r, (id) => {
      const t = (now - r.start - (r.delay.get(id) ?? 0)) / 1000;
      const k = spring(t);
      if (k < 0.999) done = false;
      return k;
    });
    if (done) finishTidy();
    else r.raf = requestAnimationFrame(frame);
  };
  r.raf = requestAnimationFrame(frame);
  return true;
}
