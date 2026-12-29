// 図をファイルに保存する・読みこむ。ブラウザにも自動で覚えておき、読みこみなおしても図が残るようにする。
//
// ファイルの形：{ "kind": "diagram", "version": 1, "nodes": [...], "edges": [...] }
// 部品と線は、undo の控え（Snap）と同じ形。位置・大きさ・入れ子・項目・詳細設計の値が入る。
// ペンの書きこみがあれば "ink" に入れる（なければ書かない。古い版で開いても、書きこみが消えるだけ）。

import { PARTS, type PartKind } from "./parts";
import { type HNode, type Ink, ordered, type Snap, useStore } from "./store";

const KEY = "diagram";
const VERSION = 1;

export function diagramText(): string {
  const { nodes, edges, ink } = useStore.getState().snap();
  const doc = { kind: "diagram", version: VERSION, nodes, edges, ...(ink?.length ? { ink } : {}) };
  return `${JSON.stringify(doc, null, 2)}\n`;
}

/** ファイルの中身を読む。読めないときは、理由（画面の言葉の鍵）を返す。 */
export function readDiagram(text: string): Snap | { error: string } {
  let doc: unknown;
  try {
    doc = JSON.parse(text);
  } catch {
    return { error: "JSON として読めません" };
  }
  const d = doc as {
    kind?: unknown;
    version?: unknown;
    nodes?: unknown;
    edges?: unknown;
    ink?: unknown;
  };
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
  return { nodes: ordered(fixed), edges, ink: readInk(d.ink) };
}

/** 書きこみを読む。形の違うものは捨てる（図そのものは開ける）。 */
function readInk(raw: unknown): Ink[] {
  if (!Array.isArray(raw)) return [];
  return raw
    .filter(
      (k): k is Ink =>
        typeof k?.id === "string" &&
        Array.isArray(k.d) &&
        k.d.length >= 4 &&
        k.d.length % 2 === 0 &&
        k.d.every((v: unknown) => typeof v === "number" && Number.isFinite(v)),
    )
    .map((k) => ({ id: k.id, d: k.d }));
}

/** 図を置きかえる。undo で前の図に戻せる。 */
export function replaceDiagram(next: Snap) {
  const s = useStore.getState();
  const before = s.snap();
  useStore.setState({ nodes: next.nodes, edges: next.edges as never, ink: next.ink ?? [] });
  s.commit(before);
}

/**
 * URL の ?example=<名前> で指定された見本の図の名前（なければ null）。
 * 読んだら URL から外し、読みこみなおしたときに利用者の変更を見本で上書きしないようにする。
 */
export function takeExampleName(): string | null {
  const url = new URL(location.href);
  const name = url.searchParams.get("example");
  if (name === null) return null;
  url.searchParams.delete("example");
  history.replaceState(history.state, "", url);
  return /^[a-z0-9-]{1,40}$/.test(name) ? name : null;
}

/** 見本の図（public/examples/<名前>.json）を取ってくる。読めないときは、理由を返す。 */
export async function fetchExample(name: string): Promise<Snap | { error: string }> {
  try {
    const res = await fetch(`${import.meta.env.BASE_URL}examples/${name}.json`);
    // 開発用のサーバーは、ないファイルにも index.html を返すので、JSON かどうかも見る
    if (!res.ok || !res.headers.get("content-type")?.includes("json")) {
      return { error: "見本の図が見つかりません" };
    }
    return readDiagram(await res.text());
  } catch {
    return { error: "見本の図が見つかりません" };
  }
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
    if (s.nodes === prev.nodes && s.edges === prev.edges && s.ink === prev.ink) return;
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
