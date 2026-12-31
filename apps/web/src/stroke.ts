// ペンで描いた線を読む。離した瞬間に、次の順で決める。
//
// 1. 部品から別の部品へなぞった → 線でつなぐ
// 2. 部品を囲んで、描きはじめに戻ってきた → VPC・サブネットの箱にする
// 3. どちらでもない → 書きこみとして残す（図と一緒に保存するが、コードには出さない）
//
// ここは座標と部品だけを見る。図を書きかえるのは Pen.tsx。

import { absOf, sizeOf, type XY } from "./geometry";
import { canNest, MIN_BOX, type PartKind, type Verdict } from "./parts";
import type { HNode } from "./store";

/** 描いた線の読み方。 */
export type Reading =
  | { kind: "connect"; from: string; to: string }
  | { kind: "enclose"; ids: string[] }
  | { kind: "ink" };

/** 前の点からこれより近い点は捨てる（キャンバス上の距離）。線が軽くなり、形はほとんど変わらない。 */
const STEP = 2;

/** 描いた点を間引く。 */
export function thin(points: XY[]): XY[] {
  const out: XY[] = [];
  for (const p of points) {
    const last = out.at(-1);
    if (!last || Math.hypot(p.x - last.x, p.y - last.y) >= STEP) out.push(p);
  }
  const end = points.at(-1);
  if (end && out.at(-1) !== end) out.push(end);
  return out;
}

/** 線の長さ（キャンバス上の距離）。 */
export function lengthOf(points: XY[]): number {
  let total = 0;
  for (let i = 1; i < points.length; i++) {
    total += Math.hypot(points[i].x - points[i - 1].x, points[i].y - points[i - 1].y);
  }
  return total;
}

/**
 * 描いた線が「囲んだ」形か。描きはじめと描きおわりが近く、ぐるりと回っていれば true。
 * 点はキャンバス上の座標で、間引いたあと（thin）のもの。
 */
export function isClosed(points: XY[]): boolean {
  // 手で描く円は端がぴったり合わないので、端どうしの近さは線の長さに比べてゆるく見る。
  // 短い線や点の少ない線は、チョンと描いただけとして囲みに数えない
  const s = points[0];
  const e = points.at(-1);
  if (!s || !e || points.length < 8) return false;
  const len = lengthOf(points);
  return len >= 120 && Math.hypot(e.x - s.x, e.y - s.y) <= Math.max(30, len * 0.2);
}

/** 点が多角形の中にあるか（交わる回数を数える）。 */
export function inside(poly: XY[], p: XY): boolean {
  let hit = false;
  for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
    const a = poly[i];
    const b = poly[j];
    if (a.y > p.y !== b.y > p.y && p.x < ((b.x - a.x) * (p.y - a.y)) / (b.y - a.y) + a.x) {
      hit = !hit;
    }
  }
  return hit;
}

/** その点にある部品（箱とメモは除く）。重なっていれば、上に描かれているほう。 */
export function pieceAt(nodes: HNode[], p: XY): HNode | null {
  let best: HNode | null = null;
  for (const n of nodes) {
    if (n.type !== "piece") continue;
    const a = absOf(nodes, n.id);
    const { w, h } = sizeOf(n);
    if (p.x < a.x || p.x > a.x + w || p.y < a.y || p.y > a.y + h) continue;
    best = n;
  }
  return best;
}

/** 線を読む。 */
export function readStroke(points: XY[], nodes: HNode[]): Reading {
  const start = points[0];
  const end = points.at(-1);
  if (!start || !end || points.length < 2) return { kind: "ink" };
  const a = pieceAt(nodes, start);
  const b = pieceAt(nodes, end);
  if (a && b && a.id !== b.id) return { kind: "connect", from: a.id, to: b.id };
  if (!isClosed(points)) return { kind: "ink" };
  // 中心が囲みの中にある部品。箱ごと囲んだなら、中身は箱と一緒に動くので数えない
  const centre = (n: HNode): XY => {
    const p = absOf(nodes, n.id);
    const { w, h } = sizeOf(n);
    return { x: p.x + w / 2, y: p.y + h / 2 };
  };
  const hit = new Set(nodes.filter((n) => inside(points, centre(n))).map((n) => n.id));
  const ids = [...hit].filter((id) => {
    const n = nodes.find((m) => m.id === id);
    return !n?.parentId || !hit.has(n.parentId);
  });
  return ids.length ? { kind: "enclose", ids } : { kind: "ink" };
}

/** 囲んだ部品を、どんな箱に入れるか。 */
export type Wrap =
  | { ok: true; parent: string | undefined; make: ("vpc" | "subnet")[] }
  | { ok: false; why: string; fix: string; culprit?: string };

/**
 * 囲んだ部品から、作る箱を決める。
 * - サブネットだけ（と、メモ）を囲んだ → VPC
 * - サブネットで動く部品を、VPC の中で囲んだ → サブネット
 * - サブネットで動く部品を、箱の外で囲んだ → VPC とサブネットを一度に
 * どれにも当たらなければ、理由を返す（線は書きこみとして残す）。
 */
export function wrapFor(nodes: HNode[], ids: string[], t: (s: string) => string): Wrap {
  const picked = ids.map((id) => nodes.find((n) => n.id === id)).filter((n) => !!n);
  const parents = new Set(picked.map((n) => n.parentId));
  if (parents.size > 1) {
    return {
      ok: false,
      why: t("別々の箱にある部品は、まとめて囲めません。"),
      fix: t("同じ箱の中の部品だけを囲んでください。"),
    };
  }
  const parent = picked[0]?.parentId;
  const parentKind = nodes.find((n) => n.id === parent)?.data.kind;
  const real = picked.filter((n) => n.data.kind !== "note");
  if (!real.length) return { ok: false, why: "", fix: "" };
  const kinds = real.map((n) => n.data.kind as PartKind);
  const want: "vpc" | "subnet" = kinds.includes("subnet") ? "vpc" : "subnet";
  for (const n of real) {
    const v: Verdict = canNest(n.data.kind as PartKind, want);
    if (!v.ok) return { ...v, culprit: n.id };
  }
  if (want === "vpc") {
    return parent === undefined
      ? { ok: true, parent, make: ["vpc"] }
      : { ok: false, why: t("もう VPC の中にあります。"), fix: "" };
  }
  if (parent === undefined) return { ok: true, parent, make: ["vpc", "subnet"] };
  if (parentKind === "vpc") return { ok: true, parent, make: ["subnet"] };
  return {
    ok: false,
    why: t("もうサブネットの中にあります。"),
    fix: t("サブネットの箱ごと囲むと、VPC にできます。"),
  };
}

/** 箱の中の余白（部品を箱に落としたときと同じ）。 */
const PAD = 24;
const TOP = 48;

/** 中身を囲む箱の、キャンバス上の位置と大きさ。 */
export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export function frame(nodes: HNode[], ids: string[], kind: "vpc" | "subnet"): Rect {
  const rects = ids.flatMap((id) => {
    const n = nodes.find((m) => m.id === id);
    return n ? [{ ...absOf(nodes, id), ...sizeOf(n) }] : [];
  });
  return around(rects, kind);
}

/** いくつかの四角を、余白をとって囲む箱。 */
export function around(rects: Rect[], kind: "vpc" | "subnet"): Rect {
  let x0 = Number.POSITIVE_INFINITY;
  let y0 = Number.POSITIVE_INFINITY;
  let x1 = Number.NEGATIVE_INFINITY;
  let y1 = Number.NEGATIVE_INFINITY;
  for (const r of rects) {
    x0 = Math.min(x0, r.x);
    y0 = Math.min(y0, r.y);
    x1 = Math.max(x1, r.x + r.w);
    y1 = Math.max(y1, r.y + r.h);
  }
  const w = Math.max(MIN_BOX[kind].w, x1 - x0 + PAD * 2);
  const h = Math.max(MIN_BOX[kind].h, y1 - y0 + TOP + PAD);
  return { x: Math.round(x0 - PAD), y: Math.round(y0 - TOP), w: Math.round(w), h: Math.round(h) };
}

/** 線を、なめらかな SVG の path にする（点と点の中点を通る 2 次曲線）。 */
export function pathOf(d: number[]): string {
  if (d.length < 4) return "";
  let s = `M${d[0]} ${d[1]}`;
  for (let i = 2; i < d.length - 2; i += 2) {
    const mx = (d[i] + d[i + 2]) / 2;
    const my = (d[i + 1] + d[i + 3]) / 2;
    s += `Q${d[i]} ${d[i + 1]} ${mx} ${my}`;
  }
  return `${s}L${d.at(-2)} ${d.at(-1)}`;
}

/** 点から書きこみまでの、いちばん近い距離（キャンバス上）。 */
export function distanceTo(d: number[], p: XY): number {
  // 点 1 つだけの書きこみは、その点までの距離
  let best = d.length >= 2 ? Math.hypot(d[0] - p.x, d[1] - p.y) : Number.POSITIVE_INFINITY;
  for (let i = 0; i + 3 < d.length; i += 2) {
    const ax = d[i];
    const ay = d[i + 1];
    const bx = d[i + 2];
    const by = d[i + 3];
    const vx = bx - ax;
    const vy = by - ay;
    const u = Math.max(
      0,
      Math.min(1, ((p.x - ax) * vx + (p.y - ay) * vy) / (vx * vx + vy * vy || 1)),
    );
    best = Math.min(best, Math.hypot(ax + vx * u - p.x, ay + vy * u - p.y));
  }
  return best;
}
