// 図をファイルに保存する・読みこむ。ブラウザにも自動で覚えておき、読みこみなおしても図が残るようにする。
//
// ファイルの形：{ "kind": "diagram", "version": 1, "nodes": [...], "edges": [...] }
// 部品と線は、undo の控え（Snap）と同じ形。位置・大きさ・入れ子・項目・詳細設計の値が入る。

import { PARTS, type PartKind } from "./parts";
import { type HNode, ordered, type Snap, useStore } from "./store";

const KEY = "diagram";
const VERSION = 1;

export function diagramText(): string {
  const { nodes, edges } = useStore.getState().snap();
  return `${JSON.stringify({ kind: "diagram", version: VERSION, nodes, edges }, null, 2)}\n`;
}

/** ファイルの中身を読む。読めないときは、理由（画面の言葉の鍵）を返す。 */
export function readDiagram(text: string): Snap | { error: string } {
  let doc: unknown;
  try {
    doc = JSON.parse(text);
  } catch {
    return { error: "JSON として読めません" };
  }
  const d = doc as { kind?: unknown; version?: unknown; nodes?: unknown; edges?: unknown };
  if (d?.kind !== "diagram" || !Array.isArray(d.nodes) || !Array.isArray(d.edges)) {
    return { error: "図のファイルではありません" };
  }
  if (typeof d.version !== "number" || d.version > VERSION) {
    return { error: "新しい版で保存された図です" };
  }
  const nodes = d.nodes as HNode[];
  const ids = new Set<string>();
  for (const n of nodes) {
    const kind = n?.data?.kind as PartKind | undefined;
    if (typeof n?.id !== "string" || !kind || !(kind in PARTS) || !n.position) {
      return { error: "知らない部品が入っています" };
    }
    ids.add(n.id);
  }
  const edges = (d.edges as Snap["edges"]).filter(
    (e) => typeof e?.id === "string" && ids.has(e.source) && ids.has(e.target),
  );
  // 入っている箱がない部品は、外に出す
  const fixed = nodes.map((n) =>
    n.parentId && !ids.has(n.parentId) ? { ...n, parentId: undefined } : n,
  );
  return { nodes: ordered(fixed), edges };
}

/** 図を置きかえる。undo で前の図に戻せる。 */
export function replaceDiagram(next: Snap) {
  const s = useStore.getState();
  const before = s.snap();
  useStore.setState({ nodes: next.nodes, edges: next.edges as never });
  s.commit(before);
}

/** ブラウザに覚えている図（なければ null）。 */
export function rememberedDiagram(): Snap | null {
  try {
    const text = localStorage.getItem(KEY);
    if (!text) return null;
    const read = readDiagram(text);
    return "error" in read ? null : read;
  } catch {
    return null;
  }
}

/** 図が変わるたびに、少し待ってからブラウザに覚える。 */
export function rememberDiagram() {
  let timer = 0;
  let last = "";
  return useStore.subscribe((s, prev) => {
    if (s.nodes === prev.nodes && s.edges === prev.edges) return;
    window.clearTimeout(timer);
    timer = window.setTimeout(() => {
      const text = diagramText();
      if (text === last) return;
      last = text;
      try {
        localStorage.setItem(KEY, text);
      } catch {
        // 覚えられなくても、図はそのまま使える
      }
    }, 400);
  });
}
