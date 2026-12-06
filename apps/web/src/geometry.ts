import { PIECE } from "./parts";
import type { HNode } from "./store";

export interface XY {
  x: number;
  y: number;
}

export const add = (a: XY, b: XY): XY => ({ x: a.x + b.x, y: a.y + b.y });
export const sub = (a: XY, b: XY): XY => ({ x: a.x - b.x, y: a.y - b.y });
export const scale = (a: XY, k: number): XY => ({ x: a.x * k, y: a.y * k });
export const len = (a: XY) => Math.hypot(a.x, a.y);

/** キャンバス上の絶対位置（箱の中の部品は、箱からの相対位置で持っているため）。 */
export function absOf(nodes: HNode[], id: string | undefined): XY {
  let x = 0;
  let y = 0;
  let cur = id;
  while (cur) {
    const n = nodes.find((m) => m.id === cur);
    if (!n) break;
    x += n.position.x;
    y += n.position.y;
    cur = n.parentId;
  }
  return { x, y };
}

export const sizeOf = (n: HNode) => ({ w: n.width ?? PIECE.w, h: n.height ?? PIECE.h });

/** 箱の中の余白。部品を箱に落としたときの置き場所（useDrag の slotIn）より少しゆるくしてある。 */
const PAD = 12;
const TOP = 40;

export interface Limit {
  min: number;
  max: number;
}

/**
 * 箱の大きさの限界を、つかむ辺ごとに求める。
 * 中の部品がはみ出すところ、外側の箱からはみ出すところで止める。
 * 左（上）の辺を引いている間、中の部品は画面上の同じ場所にとどまるので、どの値も引いている途中で変わらない。
 */
export function resizeLimits(
  nodes: HNode[],
  id: string,
  floor: { w: number; h: number },
): Record<"left" | "right" | "top" | "bottom", Limit> {
  const me = nodes.find((n) => n.id === id);
  const free = { min: 0, max: Number.MAX_VALUE };
  if (!me) return { left: free, right: free, top: free, bottom: free };
  const { w, h } = sizeOf(me);
  const left = { min: floor.w, max: Number.MAX_VALUE };
  const right = { ...left };
  const top = { min: floor.h, max: Number.MAX_VALUE };
  const bottom = { ...top };
  for (const child of nodes) {
    if (child.parentId !== id) continue;
    const c = sizeOf(child);
    left.min = Math.max(left.min, w - child.position.x + PAD);
    right.min = Math.max(right.min, child.position.x + c.w + PAD);
    top.min = Math.max(top.min, h - child.position.y + TOP);
    bottom.min = Math.max(bottom.min, child.position.y + c.h + PAD);
  }
  const parent = me.parentId ? nodes.find((n) => n.id === me.parentId) : undefined;
  if (parent) {
    const p = sizeOf(parent);
    left.max = me.position.x + w - PAD;
    right.max = p.w - PAD - me.position.x;
    top.max = me.position.y + h - TOP;
    bottom.max = p.h - PAD - me.position.y;
  }
  return { left, right, top, bottom };
}
