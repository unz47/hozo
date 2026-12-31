import type { Edge, Node } from "@xyflow/react";
import { create } from "zustand";
import {
  BOX_SIZE,
  initialData,
  NOTE,
  type PartData,
  type PartKind,
  PIECE,
  pieceHeight,
} from "./parts";

export type HNode = Node<PartData, "piece" | "box" | "note">;

/** ペンで描いた書きこみ。d はキャンバス上の座標を x, y, x, y… と並べたもの。コードには出さない。 */
export interface Ink {
  id: string;
  d: number[];
}

/** 詳細を書きかえる。部品に表示する項目の数が変われば、そのぶんだけ部品の高さを変える（手で広げたぶんは残す）。 */
export function withData(n: HNode, data: PartData): HNode {
  if (n.type !== "piece") return { ...n, data };
  const was = pieceHeight(n.data.show.length);
  const extra = Math.max(0, (n.height ?? was) - was);
  return { ...n, data, height: pieceHeight(data.show.length) + extra };
}

/** 控えから戻すとき、いま選んでいる部品は選んだままにする。 */
const reselect = (next: HNode[], now: HNode[]): HNode[] => {
  const picked = new Set(now.filter((n) => n.selected).map((n) => n.id));
  return picked.size ? next.map((n) => (picked.has(n.id) ? { ...n, selected: true } : n)) : next;
};

/** undo 用の控え。選択中・ドラッグ中などの一時的な状態は入れない。 */
export interface Snap {
  nodes: HNode[];
  edges: Edge[];
  ink?: Ink[];
}

export type FxKind = "pop" | "shake" | "drop";

interface State {
  nodes: HNode[];
  edges: Edge[];
  ink: Ink[];
  /** ペンを持っているか（なぞってつなぐ・囲んで箱にする・書きこむ）。 */
  pen: boolean;
  /** ペンを持っているあいだ、消しゴムに持ちかえているか。 */
  eraser: boolean;
  past: Snap[];
  future: Snap[];
  /** 部品ごとの演出。n が変わるたびに 1 回再生する。 */
  fx: Record<string, { kind: FxKind; n: number }>;
  /** いま上にいる箱。 */
  hotBox: { id: string; ok: boolean } | null;
  /** コードや権限の行に乗っているあいだ、光らせる部品・線。 */
  glow: string[];
  /** はまらずに巻き戻る線。座標はキャンバス上の位置。 */
  retract: {
    from: { x: number; y: number };
    to: { x: number; y: number };
    shake: boolean;
    n: number;
  } | null;
  toast: { text: string; tone: "ok" | "no" | "info"; n: number } | null;
  muted: boolean;

  setNodes: (f: (nodes: HNode[]) => HNode[]) => void;
  setEdges: (f: (edges: Edge[]) => Edge[]) => void;
  snap: () => Snap;
  commit: (before: Snap) => void;
  undo: () => void;
  redo: () => void;
  play: (ids: string[], kind: FxKind) => void;
  say: (text: string, tone?: "ok" | "no" | "info") => void;
}

let fxCount = 0;

export function makeNode(
  kind: PartKind,
  id: string,
  x: number,
  y: number,
  parentId?: string,
): HNode {
  const box = kind === "vpc" || kind === "subnet";
  const size = box ? BOX_SIZE[kind] : kind === "note" ? NOTE : PIECE;
  return {
    id,
    type: box ? "box" : kind === "note" ? "note" : "piece",
    position: { x, y },
    parentId,
    width: size.w,
    height: size.h,
    zIndex: kind === "vpc" ? 0 : kind === "subnet" ? 1 : 2,
    data: initialData(kind),
  };
}

function initialNodes(): HNode[] {
  const nodes = [
    makeNode("vpc", "vpc-1", 36, 60),
    makeNode("subnet", "subnet-1", 36, 72, "vpc-1"),
    makeNode("lambda", "lambda-1", 600, 70),
    makeNode("dynamodb", "dynamodb-1", 804, 200),
    makeNode("s3", "s3-1", 600, 320),
    makeNode("lambda", "lambda-2", 804, 440),
  ];
  // 計測用：?n=60 で部品を足して、数が増えたときの滑らかさを見る
  const extra = Number(new URLSearchParams(location.search).get("n") ?? 0);
  const kinds: PartKind[] = ["lambda", "dynamodb", "s3"];
  for (let i = 0; i < extra; i++) {
    nodes.push(makeNode(kinds[i % 3], `x-${i}`, 36 + (i % 8) * 200, 580 + Math.floor(i / 8) * 120));
  }
  return nodes;
}

function strip(nodes: HNode[]): HNode[] {
  return nodes.map((n) => ({
    id: n.id,
    type: n.type,
    position: { ...n.position },
    parentId: n.parentId,
    width: n.width,
    height: n.height,
    zIndex: n.zIndex,
    data: n.data,
  }));
}

const same = (a: Snap, b: Snap) => JSON.stringify(a) === JSON.stringify(b);

export const useStore = create<State>((set, get) => ({
  nodes: initialNodes(),
  edges: [],
  ink: [],
  pen: false,
  eraser: false,
  past: [],
  future: [],
  fx: {},
  retract: null,
  hotBox: null,
  glow: [],
  toast: null,
  muted: false,

  setNodes: (f) => set((s) => ({ nodes: f(s.nodes) })),
  setEdges: (f) => set((s) => ({ edges: f(s.edges) })),
  snap: () => ({
    nodes: strip(get().nodes),
    edges: get().edges.map((e) => ({
      id: e.id,
      source: e.source,
      target: e.target,
      type: e.type,
      ...(e.data ? { data: e.data } : {}),
    })),
    ink: get().ink,
  }),
  commit: (before) => {
    if (same(before, get().snap())) return;
    set((s) => ({ past: [...s.past, before], future: [] }));
  },
  undo: () => {
    const { past, future, snap } = get();
    const prev = past.at(-1);
    if (!prev) return;
    set({
      past: past.slice(0, -1),
      future: [...future, snap()],
      nodes: reselect(prev.nodes, get().nodes),
      edges: prev.edges,
      ink: prev.ink ?? [],
    });
  },
  redo: () => {
    const { past, future, snap } = get();
    const next = future.at(-1);
    if (!next) return;
    set({
      future: future.slice(0, -1),
      past: [...past, snap()],
      nodes: reselect(next.nodes, get().nodes),
      edges: next.edges,
      ink: next.ink ?? [],
    });
  },
  play: (ids, kind) =>
    set((s) => {
      const fx = { ...s.fx };
      for (const id of ids) fx[id] = { kind, n: ++fxCount };
      return { fx };
    }),
  say: (text, tone = "info") => set({ toast: { text, tone, n: ++fxCount } }),
}));

/** 親の箱が必ず子より前に並ぶようにする（React Flow の決まり）。 */
export function ordered(nodes: HNode[]): HNode[] {
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const depth = (n: HNode): number => {
    const p = n.parentId ? byId.get(n.parentId) : undefined;
    return p ? depth(p) + 1 : 0;
  };
  return nodes
    .map((n, i) => ({ n, d: depth(n), i }))
    .sort((a, b) => a.d - b.d || a.i - b.i)
    .map((x) => x.n);
}
