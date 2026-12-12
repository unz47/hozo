// 図をコードに変換する中身（Rust → WASM、packages/engine）への出入口。

import type { Edge } from "@xyflow/react";
import { useEffect, useMemo, useState } from "react";
import { create } from "zustand";
import init, { generate, layout } from "./engine-pkg/engine.js";
import { type Lang, useLang } from "./i18n";
import { titleOf } from "./parts";
import { type HNode, useStore } from "./store";

export type Group = "part" | "permission" | "wiring";
export type Verb = "read" | "write" | "send" | "receive" | "invoke" | "stream";
export type Access = "read" | "write" | "both";

export interface Block {
  id: string;
  type: string;
  group: Group;
  owners: string[];
  title: string;
  start: number;
  end: number;
}

export interface Output {
  code: string;
  blocks: Block[];
  sections: { group: Group; start: number; end: number; count: number }[];
  marks: { owner: string; start: number; end: number }[];
  permissions: {
    edge: string;
    who: string;
    what: string;
    verbs: Verb[];
    actions: string[];
    resource: string;
  }[];
  notices: { kind: "adjusted" | "pending"; text: string; ids: string[] }[];
  findings: Finding[];
  estimate: Estimate;
  /** リソースの一覧（形式によらない）。 */
  resources: { id: string; type: string; owners: string[] }[];
}

/** 月額のおおよその見積もり（packages/engine/src/cost.rs）。USD、オンデマンド、無料枠は引かない。 */
export interface Estimate {
  region: string;
  date: string;
  level: Level;
  total: number;
  fixed: number;
  unknown: number;
  items: {
    id: string;
    title: string;
    monthly: number | null;
    fixed: boolean;
    detail: string;
    /** 計算に使った想定の量。部品ごとに変えられる。 */
    usage: Partial<Record<UsageKey, number>>;
  }[];
}
export type Level = "small" | "medium" | "large";
export type UsageKey = "requests" | "stored" | "transfer" | "users";

/** 見積もりの地域と、使われ方の想定。ブラウザに覚えておく。 */
export const useEstimateSettings = create<{
  region: string;
  level: Level;
  /** 円でも見るときの、1 ドルの円（なければ USD だけ）。為替は動くので、決め打ちしない。 */
  jpy?: number;
}>(() => {
  try {
    const saved = JSON.parse(localStorage.getItem("estimate") ?? "null");
    if (saved?.region && saved?.level) return saved;
  } catch {
    // 読めなければ初期値
  }
  return { region: "ap-northeast-1", level: "medium" };
});
useEstimateSettings.subscribe((s) => {
  try {
    localStorage.setItem("estimate", JSON.stringify(s));
  } catch {
    // 保存できなくても、切り替えはできる
  }
});

/** 書き出す形式。 */
export type Format = "cfn" | "cdk" | "terraform";
export const FORMATS: {
  id: Format;
  label: string;
  name: string;
  /** 保存するときのファイル名。 */
  file: string;
  /** 行のコメントの書き方。 */
  comment: string;
  mime: string;
}[] = [
  {
    id: "cfn",
    label: "CFN",
    name: "CloudFormation",
    file: "template.yaml",
    comment: "#",
    mime: "application/yaml",
  },
  {
    id: "cdk",
    label: "CDK",
    name: "CDK",
    file: "stack.ts",
    comment: "//",
    mime: "text/plain",
  },
  {
    id: "terraform",
    label: "Terraform",
    name: "Terraform",
    file: "main.tf",
    comment: "#",
    mime: "text/plain",
  },
];

/**
 * 持ち出すコード。お知らせ（補ったこと・まだコードに出ないもの）を、頭にコメントで書いておく。
 * `heading` は見出しの言葉（画面の言葉に合わせて、呼ぶ側が訳して渡す）。
 */
export function fileText(
  out: Output,
  format: Format,
  heading: { adjusted: string; pending: string },
): string {
  const c = FORMATS.find((f) => f.id === format)?.comment ?? "#";
  const head: string[] = [];
  for (const kind of ["adjusted", "pending"] as const) {
    const list = out.notices.filter((n) => n.kind === kind);
    if (list.length === 0) continue;
    head.push(`${c} ${heading[kind]}`);
    for (const n of list) head.push(`${c} - ${n.text.replace(/\s*\n\s*/g, " ")}`);
    head.push("");
  }
  return `${head.join("\n")}${out.code}\n`;
}

/** 選んでいる形式。ブラウザに覚えておく。 */
export const useFormat = create<{ format: Format }>(() => {
  try {
    const saved = localStorage.getItem("format");
    if (FORMATS.some((f) => f.id === saved)) return { format: saved as Format };
  } catch {
    // 読めなければ CloudFormation
  }
  return { format: "cfn" };
});
useFormat.subscribe((s) => {
  try {
    localStorage.setItem("format", s.format);
  } catch {
    // 保存できなくても、切り替えはできる
  }
});

/** 危険箇所（packages/engine/src/rules.rs）。必ず、なぜ危ないかと、どう直すかが付く。 */
export interface Finding {
  rule: string;
  level: "danger" | "caution";
  /** 先頭が主な部品。 */
  ids: string[];
  title: string;
  why: string;
  fix: string;
}

/** いまの図の危険箇所。生成結果（ドック）が書きこみ、部品と詳細カードが読む。 */
export const useFindings = create<{ list: Finding[] }>(() => ({ list: [] }));
/** いまの図のリソースの一覧。生成結果（ドック）が書きこみ、詳細設計の欄が読む。 */
export const useResources = create<{ list: Output["resources"] }>(() => ({ list: [] }));

/** 部品・線ごとの、いちばん重い危険箇所。 */
export const levelOf = (list: Finding[], id: string) =>
  list.some((f) => f.ids.includes(id) && f.level === "danger")
    ? "danger"
    : list.some((f) => f.ids.includes(id))
      ? "caution"
      : "";

/** できることの呼び名（画面に出すときは t() を通す）。 */
export const VERBS: Record<Verb, string> = {
  read: "読む",
  write: "書く",
  send: "送る",
  receive: "受け取る",
  invoke: "呼び出す",
  stream: "変更を受け取る",
};

/** 「読む・書く」を選べる線か（関数から、テーブルかバケットへ）。 */
export const hasAccess = (source?: string, target?: string) =>
  source === "lambda" && (target === "dynamodb" || target === "s3");

const EMPTY: Output = {
  code: "",
  blocks: [],
  sections: [],
  marks: [],
  permissions: [],
  notices: [],
  findings: [],
  estimate: { region: "", date: "", level: "medium", total: 0, fixed: 0, unknown: 0, items: [] },
  resources: [],
};

/** 変換にかかった時間（ミリ秒）。「ドロップからコード反映まで 100ms 以内」を数字で確かめる。 */
export const engineTiming = { last: 0, max: 0, runs: 0 };

const loading = init();
let loaded = false;
loading.then(() => {
  loaded = true;
});

/** 図を整えたあとの位置と大きさ（packages/engine の layout）。読みこみ前なら null。 */
export interface Placed {
  id: string;
  x: number;
  y: number;
  w: number;
  h: number;
}
export function layoutOf(input: unknown): Placed[] | null {
  if (!loaded) return null;
  return JSON.parse(layout(JSON.stringify(input))) as Placed[];
}

// 部品を動かしている間は、位置しか変わらない。コードに関係する中身が同じなら、前の文字列をそのまま返す
let prev: { nodes: HNode[]; edges: Edge[]; lang: Lang; extra: string; json: string } = {
  nodes: [],
  edges: [],
  lang: "ja",
  extra: "",
  json: "",
};
function toJson(nodes: HNode[], edges: Edge[], lang: Lang, extra: string): string {
  const same =
    lang === prev.lang &&
    extra === prev.extra &&
    edges === prev.edges &&
    nodes.length === prev.nodes.length &&
    nodes.every((n, i) => {
      const p = prev.nodes[i];
      return p.id === n.id && p.data === n.data && p.parentId === n.parentId;
    });
  if (same && prev.json) {
    prev.nodes = nodes;
    return prev.json;
  }
  const [region, level, format] = extra.split("|");
  const json = JSON.stringify({
    lang,
    region,
    level,
    format,
    nodes: nodes.map((n) => ({
      id: n.id,
      kind: n.data.kind,
      parent: n.parentId ?? null,
      title: titleOf(n.data).title,
      props:
        n.data.cfn || n.data.cfnParts || n.data.usage
          ? { ...n.data.props, cfn: n.data.cfn, cfnParts: n.data.cfnParts, usage: n.data.usage }
          : n.data.props,
    })),
    edges: edges.map((e) => ({
      id: e.id,
      source: e.source,
      target: e.target,
      access: (e.data?.access as Access | undefined) ?? "both",
    })),
  });
  prev = { nodes, edges, lang, extra, json };
  return json;
}

/** いまの図から生成した結果。図の中身が変わったときだけ計算しなおす。 */
export function useOutput(): Output {
  const [ready, setReady] = useState(false);
  useEffect(() => {
    let alive = true;
    loading.then(() => alive && setReady(true));
    return () => {
      alive = false;
    };
  }, []);
  const lang = useLang((s) => s.lang);
  const settings = useEstimateSettings((s) => `${s.region}|${s.level}`);
  const format = useFormat((s) => s.format);
  const extra = `${settings}|${format}`;
  const json = useStore((s) => toJson(s.nodes, s.edges, lang, extra));
  return useMemo(() => {
    if (!ready) return EMPTY;
    const t0 = performance.now();
    const out = JSON.parse(generate(json)) as Output;
    engineTiming.last = performance.now() - t0;
    engineTiming.max = Math.max(engineTiming.max, engineTiming.last);
    engineTiming.runs++;
    return out;
  }, [json, ready]);
}
