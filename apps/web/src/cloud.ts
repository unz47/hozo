// Hozo Cloud（AI レビュー）とのやりとり。形は docs/cloud-api.md。
//
// サーバーとプロンプトは非公開のリポジトリにある。ここにあるのは、つなぐ側だけ：
// ログイン、図を送る、提案を確かめる、提案を図に適用する。
// つなぐ先（VITE_HOZO_CLOUD_URL）がないビルドでは、何もしない（画面にも出さない）。

import type { Edge } from "@xyflow/react";
import { create } from "zustand";
import { type Access, type Finding, hasAccess, useFindings } from "./engine";
import { absOf, sizeOf, type XY } from "./geometry";
import { t, useLang } from "./i18n";
import {
  canConnect,
  canNest,
  FIELDS,
  type Field,
  PARTS,
  type PartKind,
  TARGETS,
  titleOf,
  type Value,
} from "./parts";
import { knock } from "./sound";
import { type HNode, makeNode, ordered, type Snap, useStore, withData } from "./store";

const raw = (import.meta.env.VITE_HOZO_CLOUD_URL as string | undefined) ?? "";
/** つなぐ先。空なら AI の機能は出さない。 */
export const CLOUD_URL = raw.trim().replace(/\/+$/, "");
/** ベータの対象外のアカウントに案内する、申しこみの場所。空なら案内しない。 */
export const JOIN_URL = (
  (import.meta.env.VITE_HOZO_CLOUD_JOIN_URL as string | undefined) ?? ""
).trim();

const TOKEN_KEY = "hozo-cloud-token";
const CONSENT_KEY = "hozo-cloud-consent";
/** 送れる本文の大きさ（サーバーと同じ）。 */
const MAX_BODY = 300 * 1024;
/** これより待っても答えが来なければ、やめる。 */
const TIMEOUT_MS = 120_000;

function load(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}
function save(key: string, value: string | null) {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    // 覚えられなくても、このページを開いているあいだは使える
  }
}

/**
 * ログインから戻ったときの `#hozo_token=…`（できた）か `#hozo_error=…`（できなかった）を受け取り、
 * URL から消す（履歴にも残さない）。ほかの `#` の値は残す。
 */
function takeReturn(): { token: string | null; failed: boolean } {
  const hash = location.hash.slice(1);
  if (!hash.includes("hozo_token=") && !hash.includes("hozo_error=")) {
    return { token: null, failed: false };
  }
  const params = new URLSearchParams(hash);
  const token = params.get("hozo_token")?.trim() || null;
  const failed = params.has("hozo_error");
  params.delete("hozo_token");
  params.delete("hozo_error");
  const rest = params.toString();
  history.replaceState(
    history.state,
    "",
    `${location.pathname}${location.search}${rest ? `#${rest}` : ""}`,
  );
  return { token, failed: failed && !token };
}

// --- やりとりの形 ---

export interface Me {
  login: string;
  limitPerDay: number;
  remainingToday: number;
}

export type Op =
  | { op: "set_prop"; node: string; key: string; value: string | number | boolean }
  | { op: "set_access"; edge: string; access: Access }
  | { op: "remove_edge"; edge: string }
  | { op: "add_edge"; source: string; target: string; access?: Access }
  | { op: "move_into"; node: string; parent: string | null }
  | {
      op: "add_node";
      ref: string;
      kind: string;
      title?: string;
      parent?: string | null;
      props?: Record<string, string | number | boolean>;
    };

export interface Proposal {
  id: string;
  title: string;
  why: string;
  level?: string;
  ops: Op[];
}

export interface Review {
  summary: string;
  proposals: Proposal[];
  remainingToday?: number;
}

export type CloudErrorCode =
  | "bad_request"
  | "auth"
  | "not_allowed"
  | "too_large"
  | "limit"
  | "unavailable"
  | "login"
  | "ai"
  | "timeout"
  | "network"
  | "server";

export class CloudError extends Error {
  code: CloudErrorCode;
  resetAt?: string;
  constructor(code: CloudErrorCode, resetAt?: string) {
    super(code);
    this.code = code;
    this.resetAt = resetAt;
  }
}

const STATUS: Record<number, CloudErrorCode> = {
  400: "bad_request",
  401: "auth",
  403: "not_allowed",
  413: "too_large",
  429: "limit",
  502: "ai",
};

// --- 画面と共有する状態 ---

interface CloudState {
  token: string | null;
  me: Me | null;
  consent: boolean;
  /** 同意を待っている頼みごと。 */
  asking: { focus?: string; about?: string } | null;
  /** 答えを待っている頼みごと。 */
  busy: { focus?: string; about?: string } | null;
  result: { review: Review; focus?: string; about?: string } | null;
  error: { code: CloudErrorCode; resetAt?: string } | null;
  /** 適用した提案と、適用する前の控え（undo で戻されたかを、控えが残っているかで見る）。 */
  applied: Record<string, Snap>;
  dismissed: string[];
}

export const useCloud = create<CloudState>(() => {
  const back = CLOUD_URL ? takeReturn() : { token: null, failed: false };
  const fresh = back.token;
  if (fresh) save(TOKEN_KEY, fresh);
  return {
    token: CLOUD_URL ? (fresh ?? load(TOKEN_KEY)) : null,
    me: null,
    consent: load(CONSENT_KEY) === "1",
    asking: null,
    busy: null,
    result: null,
    error: back.failed ? { code: "login" } : null,
    applied: {},
    dismissed: [],
  };
});

export function signIn() {
  const back = location.href.split("#")[0];
  location.assign(`${CLOUD_URL}/auth/github/start?return=${encodeURIComponent(back)}`);
}

export function signOut() {
  save(TOKEN_KEY, null);
  useCloud.setState({ token: null, me: null });
}

async function call(path: string, init: RequestInit = {}): Promise<unknown> {
  const token = useCloud.getState().token;
  let res: Response;
  try {
    res = await fetch(`${CLOUD_URL}${path}`, {
      ...init,
      headers: { ...(init.headers as Record<string, string>), Authorization: `Bearer ${token}` },
    });
  } catch (e) {
    if (init.signal?.aborted) throw e;
    throw new CloudError("network");
  }
  if (res.ok) {
    try {
      return await res.json();
    } catch {
      throw new CloudError("server");
    }
  }
  let body: { error?: unknown; resetAt?: unknown } = {};
  try {
    body = await res.json();
  } catch {
    // 本文がなくても、状態の番号で分かる
  }
  if (res.status === 401) signOut();
  // 429 でも、回数切れ（error: limit）と分からないときは、いまは使えないとだけ伝える（サーバーを止めたときなど）
  const code =
    res.status === 429 && body?.error !== "limit"
      ? "unavailable"
      : (STATUS[res.status] ?? "server");
  throw new CloudError(code, typeof body?.resetAt === "string" ? body.resetAt : undefined);
}

/**
 * 開かれたことを 1 回だけ知らせる（docs/cloud-api.md の `POST {URL}/pv`）。
 * 送るのは参照元のドメイン・URL の utm_source・画面の言語だけ。Cookie も、端末に残す ID も使わない。
 * sendBeacon の text/plain は CORS のプリフライトがいらず、答えも待たない（ページの表示を遅らせない）。
 */
export function countVisit() {
  if (!CLOUD_URL || !shouldCount(navigator, location)) return;
  const body = JSON.stringify({
    ref: refHost(document.referrer, location.host),
    src: new URLSearchParams(location.search).get("utm_source"),
    lang: useLang.getState().lang,
  });
  try {
    navigator.sendBeacon(`${CLOUD_URL}/pv`, new Blob([body], { type: "text/plain" }));
  } catch {
    // 数えられなくても、画面は困らない
  }
}

/** よそのサイトから来たときだけ、そのサイトのドメイン。 */
function refHost(referrer: string, self: string): string | null {
  try {
    const host = new URL(referrer).host;
    return host && host !== self ? host : null;
  } catch {
    return null;
  }
}

const VISIT_KEY = "hozo-visit-counted";

/**
 * この訪問を数えてよいか。Do Not Track・Global Privacy Control が有効なら送らない（README の約束）。
 * 自動で動かしているブラウザ（テスト）と、https でないページ（手元の確認）も数えない。
 * 同じタブで開き直したときは、最初の 1 回だけ数える。
 */
export function shouldCount(nav: Navigator, loc: Location): boolean {
  const privacy = nav as Navigator & { globalPrivacyControl?: boolean };
  if (privacy.globalPrivacyControl === true || nav.doNotTrack === "1") return false;
  if (nav.webdriver || loc.protocol !== "https:") return false;
  try {
    if (sessionStorage.getItem(VISIT_KEY)) return false;
    sessionStorage.setItem(VISIT_KEY, "1");
  } catch {
    // 使えない環境では、開くたびに数える
  }
  return true;
}

/** ログインしている人と、今日あと何回使えるか。 */
export async function loadMe() {
  try {
    const me = (await call("/me")) as Me;
    if (typeof me?.login === "string") useCloud.setState({ me });
  } catch (e) {
    // ログインし直しが要るときと、ベータの対象外のときは、押す前に伝える
    if (e instanceof CloudError && (e.code === "auth" || e.code === "not_allowed"))
      useCloud.setState({ error: { code: e.code } });
  }
}

// --- 送るもの ---

/** 部品の種類ごとの項目と、つながる相手。AI はこの決まりの中でだけ提案する。 */
export function catalog() {
  const parts: Record<string, unknown> = {};
  for (const kind of Object.keys(PARTS) as PartKind[]) {
    parts[kind] = {
      label: t(PARTS[kind].name),
      box: PARTS[kind].box,
      fields: FIELDS[kind].map((f) => ({
        key: f.key,
        label: t(f.label),
        type: f.type,
        ...(f.unit ? { unit: t(f.unit) } : {}),
        ...(f.options ? { options: f.options } : {}),
        init: f.init,
      })),
      targets: TARGETS[kind] ?? [],
    };
  }
  return { parts };
}

/** エンジンに渡すのと同じ形の図。詳細設計（cfn・cfnParts）と想定の量（usage）は入れない。 */
export function graphOf(nodes: HNode[], edges: Edge[]) {
  return {
    nodes: nodes.map((n) => ({
      id: n.id,
      kind: n.data.kind,
      parent: n.parentId ?? null,
      title: titleOf(n.data).title,
      props: n.data.props,
    })),
    edges: edges.map((e) => ({
      id: e.id,
      source: e.source,
      target: e.target,
      access: (e.data?.access as Access | undefined) ?? "both",
    })),
  };
}

/** 答えの形を確かめる。おかしなところは落とす（操作の中身は、適用する前に checkProposal で見る）。 */
function readReview(data: unknown): Review {
  const d = data as { summary?: unknown; proposals?: unknown; remainingToday?: unknown };
  if (typeof d?.summary !== "string" || !Array.isArray(d.proposals)) {
    throw new CloudError("server");
  }
  const proposals = (d.proposals as Proposal[]).filter(
    (p) =>
      typeof p?.id === "string" &&
      typeof p.title === "string" &&
      typeof p.why === "string" &&
      Array.isArray(p.ops),
  );
  return {
    summary: d.summary,
    proposals,
    remainingToday: typeof d.remainingToday === "number" ? d.remainingToday : undefined,
  };
}

export async function review(opts: { focus?: string; signal?: AbortSignal }): Promise<Review> {
  const { nodes, edges } = useStore.getState();
  const body = JSON.stringify({
    version: 1,
    lang: useLang.getState().lang,
    catalog: catalog(),
    graph: graphOf(nodes, edges),
    findings: useFindings.getState().list satisfies Finding[],
    ...(opts.focus ? { focus: opts.focus } : {}),
  });
  if (new Blob([body]).size > MAX_BODY) throw new CloudError("too_large");
  return readReview(
    await call("/review", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body,
      signal: opts.signal,
    }),
  );
}

let controller: AbortController | null = null;

/** 図を見てもらう。最初の 1 回は、送ってよいかを先に聞く。`about` は画面に出す、指摘の見出し。 */
export async function startReview(focus?: string, about?: string) {
  const s = useCloud.getState();
  if (!s.token || s.busy) return;
  if (!s.consent) {
    useCloud.setState({ asking: { focus, about } });
    return;
  }
  const c = new AbortController();
  controller = c;
  let late = false;
  const timer = window.setTimeout(() => {
    late = true;
    c.abort();
  }, TIMEOUT_MS);
  useCloud.setState({ busy: { focus, about }, asking: null, error: null, result: null });
  try {
    const r = await review({ focus, signal: c.signal });
    useCloud.setState((cur) => ({
      result: { review: r, focus, about },
      applied: {},
      dismissed: [],
      me:
        cur.me && r.remainingToday !== undefined
          ? { ...cur.me, remainingToday: r.remainingToday }
          : cur.me,
    }));
  } catch (e) {
    if (e instanceof CloudError) {
      useCloud.setState((cur) => ({
        error: { code: e.code, resetAt: e.resetAt },
        me: e.code === "limit" && cur.me ? { ...cur.me, remainingToday: 0 } : cur.me,
      }));
    } else if (late) {
      useCloud.setState({ error: { code: "timeout" } });
    } else if (!c.signal.aborted) {
      useCloud.setState({ error: { code: "network" } });
    }
  } finally {
    window.clearTimeout(timer);
    if (controller === c) {
      controller = null;
      useCloud.setState({ busy: null });
    }
  }
}

export function cancelReview() {
  controller?.abort();
}

export function agree() {
  const asking = useCloud.getState().asking;
  save(CONSENT_KEY, "1");
  useCloud.setState({ consent: true, asking: null });
  void startReview(asking?.focus, asking?.about);
}

export function decline() {
  useCloud.setState({ asking: null });
}

// --- 提案を確かめる・適用する ---

type Check = { ok: true } | { ok: false; reason: string };
type Outcome =
  | { ok: true; nodes: HNode[]; edges: Edge[]; touched: string[] }
  | { ok: false; reason: string };

/** 知らない操作の名前（型の上ではありえない値も来るので、unknown として読む）。 */
const opName = (op: unknown) => (op as { op?: unknown } | null)?.op;
const no = (reason: string) => ({ ok: false, reason }) as const;
const ACCESS: Access[] = ["read", "write", "both"];

/** 項目に入れる値を、エディタの持ち方（数も文字列で持つ）にそろえる。入れられなければ理由を返す。 */
function valueFor(
  kind: PartKind,
  key: unknown,
  value: unknown,
): { ok: true; key: string; value: Value } | { ok: false; reason: string } {
  const field = FIELDS[kind].find((f) => f.key === key);
  if (!field) {
    return no(
      t("{a} に「{key}」という項目はありません。", { a: t(PARTS[kind].name), key: String(key) }),
    );
  }
  const bad = no(
    t("{label} に入れられない値です（{value}）。", { label: t(field.label), value: String(value) }),
  );
  switch (field.type) {
    case "toggle":
      return typeof value === "boolean" ? { ok: true, key: field.key, value } : bad;
    case "select":
      return typeof value === "string" && field.options?.includes(value)
        ? { ok: true, key: field.key, value }
        : bad;
    case "number": {
      const n = typeof value === "string" && value.trim() ? Number(value) : value;
      return typeof n === "number" && Number.isFinite(n)
        ? { ok: true, key: field.key, value: String(n) }
        : bad;
    }
    default:
      return typeof value === "string" || typeof value === "number"
        ? { ok: true, key: field.key, value: String(value) }
        : bad;
  }
}

interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}
const MARGIN = 12;
const apart = (a: Rect, b: Rect) =>
  a.x + a.w + MARGIN <= b.x ||
  b.x + b.w + MARGIN <= a.x ||
  a.y + a.h + MARGIN <= b.y ||
  b.y + b.h + MARGIN <= a.y;

/** キャンバスの上で、ほかと重ならない場所を、start から dir の向きへ列ごとに探す。 */
function freeSpot(taken: Rect[], size: { w: number; h: number }, start: XY, dir: 1 | -1): XY {
  for (let col = 0; col < 12; col++) {
    for (let row = 0; row < 10; row++) {
      const at = { x: start.x + dir * col * (size.w + 24), y: start.y + row * 48 };
      if (taken.every((r) => apart({ ...at, ...size }, r))) return at;
    }
  }
  return start;
}

/** 箱の外にいる部品の場所（絶対位置）。skip とその中身は数えない。 */
function outerRects(nodes: HNode[], skip?: string): Rect[] {
  const inside = (n: HNode): boolean => {
    if (n.id === skip) return true;
    const parent = n.parentId ? nodes.find((m) => m.id === n.parentId) : undefined;
    return !!parent && inside(parent);
  };
  return nodes
    .filter((n) => !skip || !inside(n))
    .map((n) => ({ ...absOf(nodes, n.id), ...sizeOf(n) }));
}

/** 箱の中の空いている場所（箱からの相対位置）。なければ、いちばん下に置いて箱を広げる。 */
function placeIn(nodes: HNode[], box: HNode, child: HNode): { nodes: HNode[]; at: XY } {
  const b = sizeOf(box);
  const c = sizeOf(child);
  const siblings = nodes
    .filter((n) => n.parentId === box.id && n.id !== child.id)
    .map((n) => ({ ...n.position, ...sizeOf(n) }));
  for (let y = 44; y + c.h + 16 <= b.h; y += 24) {
    for (let x = 16; x + c.w + 16 <= b.w; x += 24) {
      if (siblings.every((r) => apart({ x, y, ...c }, r))) return { nodes, at: { x, y } };
    }
  }
  const at = { x: 16, y: Math.max(44, ...siblings.map((r) => r.y + r.h + 16)) };
  return { nodes: grow(nodes, box.id, { x: at.x + c.w + 16, y: at.y + c.h + 16 }), at };
}

/** 箱を、need（箱からの相対位置）まで届く大きさに広げる。外側の箱も、要るなら広げる。 */
function grow(nodes: HNode[], id: string, need: XY): HNode[] {
  const box = nodes.find((n) => n.id === id);
  if (!box) return nodes;
  const { w, h } = sizeOf(box);
  if (need.x <= w && need.y <= h) return nodes;
  const width = Math.max(w, need.x);
  const height = Math.max(h, need.y);
  const next = nodes.map((n) => (n.id === id ? { ...n, width, height } : n));
  return box.parentId
    ? grow(next, box.parentId, { x: box.position.x + width + 16, y: box.position.y + height + 16 })
    : next;
}

/**
 * 提案を、いまの図に順に当ててみる。エディタと同じ決まり（項目と値、つながる相手、入れ子）で確かめ、
 * 通らない操作があれば、その理由を返す。通れば、適用したあとの図を返す。
 */
export function simulate(p: Proposal, startNodes: HNode[], startEdges: Edge[]): Outcome {
  let nodes = startNodes;
  let edges = startEdges;
  const refs = new Map<string, string>();
  const touched = new Set<string>();
  const ops = Array.isArray(p.ops) ? p.ops : [];
  if (ops.length === 0 || ops.length > 20) return no(t("操作の数が決まりの外です。"));

  const idOf = (x: unknown) => (typeof x === "string" ? (refs.get(x) ?? x) : undefined);
  const nodeOf = (x: unknown) => {
    const id = idOf(x);
    return id ? nodes.find((n) => n.id === id) : undefined;
  };
  const edgeOf = (x: unknown) => edges.find((e) => e.id === x);
  const missing = (x: unknown) => no(t("「{id}」が図にありません。", { id: String(x) }));
  /** 箱 box の中に kind を置けるか。 */
  const boxFor = (kind: PartKind, parent: unknown): HNode | { ok: false; reason: string } => {
    const box = nodeOf(parent);
    if (!box) return missing(parent);
    if (box.type !== "box") {
      return no(t("「{a}」は箱ではありません。", { a: titleOf(box.data).title }));
    }
    const v = canNest(kind, box.data.kind);
    return v.ok ? box : no(v.why);
  };

  for (let i = 0; i < ops.length; i++) {
    const op = ops[i] as Op & Record<string, unknown>;
    switch (op?.op) {
      case "set_prop": {
        const n = nodeOf(op.node);
        if (!n) return missing(op.node);
        const v = valueFor(n.data.kind, op.key, op.value);
        if (!v.ok) return v;
        nodes = nodes.map((m) =>
          m.id === n.id
            ? withData(m, { ...m.data, props: { ...m.data.props, [v.key]: v.value } })
            : m,
        );
        touched.add(n.id);
        break;
      }
      case "set_access": {
        const e = edgeOf(op.edge);
        if (!e) return missing(op.edge);
        if (!ACCESS.includes(op.access))
          return no(t("知らない権限です（{v}）。", { v: String(op.access) }));
        if (!hasAccess(nodeOf(e.source)?.data.kind, nodeOf(e.target)?.data.kind)) {
          return no(t("この線では、できることを選べません。"));
        }
        edges = edges.map((m) =>
          m.id === e.id ? { ...m, data: { ...m.data, access: op.access } } : m,
        );
        touched.add(e.id);
        break;
      }
      case "remove_edge": {
        const e = edgeOf(op.edge);
        if (!e) return missing(op.edge);
        edges = edges.filter((m) => m.id !== e.id);
        touched.add(e.source).add(e.target);
        break;
      }
      case "add_edge": {
        const a = nodeOf(op.source);
        const b = nodeOf(op.target);
        if (!a) return missing(op.source);
        if (!b) return missing(op.target);
        if (a.id === b.id) return no(t("同じ部品どうしはつなげません。"));
        const v = canConnect(a.data.kind, b.data.kind);
        if (!v.ok) return no(v.why);
        const id = `${a.id}>${b.id}`;
        if (edges.some((e) => e.id === id || (e.source === a.id && e.target === b.id))) {
          return no(t("この線は、もうつながっています。"));
        }
        const access = op.access ?? "both";
        if (!ACCESS.includes(access))
          return no(t("知らない権限です（{v}）。", { v: String(access) }));
        // 「読む・書く」を選べない線では、権限の指定は使わない
        const data =
          hasAccess(a.data.kind, b.data.kind) && access !== "both" ? { access } : undefined;
        edges = [
          ...edges,
          { id, source: a.id, target: b.id, type: "cord", ...(data ? { data } : {}) },
        ];
        touched.add(a.id).add(b.id);
        break;
      }
      case "move_into": {
        const n = nodeOf(op.node);
        if (!n) return missing(op.node);
        if (op.parent === null || op.parent === undefined) {
          if (!n.parentId) break;
          // 外側の箱のすぐ右に出す
          let top = n;
          while (top.parentId)
            top = nodes.find((m) => m.id === top.parentId) ?? { ...top, parentId: undefined };
          const topAt = absOf(nodes, top.id);
          const at = freeSpot(
            outerRects(nodes, n.id),
            sizeOf(n),
            { x: topAt.x + sizeOf(top).w + 48, y: absOf(nodes, n.id).y },
            1,
          );
          nodes = nodes.map((m) =>
            m.id === n.id ? { ...m, parentId: undefined, position: at } : m,
          );
        } else {
          const box = boxFor(n.data.kind, op.parent);
          if ("ok" in box) return box;
          if (n.parentId === box.id) break;
          const placed = placeIn(nodes, box, n);
          nodes = placed.nodes.map((m) =>
            m.id === n.id ? { ...m, parentId: box.id, position: placed.at } : m,
          );
          touched.add(box.id);
        }
        touched.add(n.id);
        break;
      }
      case "add_node": {
        const kind = op.kind as PartKind;
        if (typeof op.kind !== "string" || !(op.kind in PARTS)) {
          return no(t("知らない部品です（{v}）。", { v: String(op.kind) }));
        }
        const ref = op.ref;
        if (typeof ref !== "string" || !ref || refs.has(ref) || nodes.some((n) => n.id === ref)) {
          return no(t("提案の中で、足す部品の印（{v}）が重なっています。", { v: String(ref) }));
        }
        const props: Record<string, Value> = {};
        for (const [key, value] of Object.entries(op.props ?? {})) {
          const v = valueFor(kind, key, value);
          if (!v.ok) return v;
          props[v.key] = v.value;
        }
        const name = typeof op.title === "string" ? op.title.trim() : "";
        if (name && name !== t(PARTS[kind].name) && FIELDS[kind].some((f) => f.key === "name")) {
          props.name = name;
        }
        let id = "";
        for (let k = 1; !id || nodes.some((n) => n.id === id); k++) id = `${kind}-${k}`;
        const node = makeNode(kind, id, 0, 0);
        node.data = { ...node.data, props: { ...node.data.props, ...props } };
        if (op.parent !== null && op.parent !== undefined) {
          const box = boxFor(kind, op.parent);
          if ("ok" in box) return box;
          const placed = placeIn(nodes, box, node);
          nodes = [...placed.nodes, { ...node, parentId: box.id, position: placed.at }];
          touched.add(box.id);
        } else {
          nodes = [
            ...nodes,
            { ...node, position: besideRelated(nodes, node, ref, ops.slice(i + 1), idOf) },
          ];
        }
        refs.set(ref, id);
        touched.add(id);
        break;
      }
      default:
        return no(t("知らない操作が入っています（{v}）。", { v: String(opName(op)) }));
    }
  }
  return { ok: true, nodes: ordered(nodes), edges, touched: [...touched] };
}

/**
 * 足す部品の置き場所。あとの操作で線をつなぐ相手がいれば、その横（線を出す側なら左、受ける側なら右）に、
 * いなければ図の右に置く。どちらも、ほかの部品と重ならない場所を探す。
 */
function besideRelated(
  nodes: HNode[],
  node: HNode,
  ref: string,
  later: Op[],
  idOf: (x: unknown) => string | undefined,
): XY {
  const size = sizeOf(node);
  const taken = outerRects(nodes);
  for (const op of later) {
    if (op?.op !== "add_edge" || (op.source !== ref && op.target !== ref)) continue;
    const other = nodes.find((n) => n.id === idOf(op.source === ref ? op.target : op.source));
    if (!other) continue;
    const at = absOf(nodes, other.id);
    const left = op.source === ref;
    return freeSpot(
      taken,
      size,
      { x: left ? at.x - size.w - 60 : at.x + sizeOf(other).w + 60, y: at.y },
      left ? -1 : 1,
    );
  }
  const right = taken.length ? Math.max(...taken.map((r) => r.x + r.w)) + 60 : 60;
  const top = taken.length ? Math.min(...taken.map((r) => r.y)) : 60;
  return freeSpot(taken, size, { x: right, y: top }, 1);
}

export function checkProposal(p: Proposal, nodes: HNode[], edges: Edge[]): Check {
  const r = simulate(p, nodes, edges);
  return r.ok ? { ok: true } : r;
}

/** 提案を図に適用する。まとめて 1 手なので、undo 1 回で戻る。 */
export function applyProposal(p: Proposal): boolean {
  const s = useStore.getState();
  const r = simulate(p, s.nodes, s.edges);
  if (!r.ok) {
    knock("reject");
    s.say(r.reason, "no");
    return false;
  }
  const before = s.snap();
  useStore.setState({ nodes: r.nodes, edges: r.edges });
  s.commit(before);
  if (!useStore.getState().past.includes(before)) {
    s.say(t("図はもう、この形になっています。"), "info");
    return false;
  }
  const ids = new Set(r.nodes.map((n) => n.id));
  s.play(
    r.touched.filter((id) => ids.has(id)),
    "pop",
  );
  knock("snap");
  s.say(t("「{a}」を適用しました。元に戻すで戻せます。", { a: p.title }), "ok");
  useCloud.setState((c) => ({ applied: { ...c.applied, [p.id]: before } }));
  return true;
}

export function dismiss(id: string, off: boolean) {
  useCloud.setState((c) => ({
    dismissed: off ? [...c.dismissed, id] : c.dismissed.filter((d) => d !== id),
  }));
}

// --- 提案を言葉にする ---

const ACCESS_LABEL: Record<Access, string> = {
  both: "読む・書く",
  read: "読むだけ",
  write: "書くだけ",
};

function valueText(field: Field | undefined, value: unknown): string {
  if (typeof value === "boolean") return t(value ? "オン" : "オフ");
  if (field?.type === "select") return t(String(value));
  if (field?.type === "number") return `${value}${field.unit ? ` ${t(field.unit)}` : ""}`;
  return t("「{v}」", { v: String(value) });
}

/** 提案の操作を、1 つずつふつうの言葉にする（例：「画像」の 公開ブロック を オン にする）。 */
export function describe(p: Proposal, nodes: HNode[], edges: Edge[]): string[] {
  const named = new Map<string, { name: string; kind?: PartKind }>();
  for (const n of nodes) named.set(n.id, { name: titleOf(n.data).title, kind: n.data.kind });
  const name = (id: unknown) => named.get(String(id))?.name ?? String(id);
  const edgeName = (id: unknown) => {
    const e = edges.find((m) => m.id === id);
    return e ? t("「{a}」→「{b}」", { a: name(e.source), b: name(e.target) }) : String(id);
  };
  return (Array.isArray(p.ops) ? p.ops : []).map((op) => {
    switch (op?.op) {
      case "set_prop": {
        const kind = named.get(op.node)?.kind;
        const field = kind ? FIELDS[kind].find((f) => f.key === op.key) : undefined;
        return t("「{a}」の {key} を {value} にする", {
          a: name(op.node),
          key: field ? t(field.label) : op.key,
          value: valueText(field, op.value),
        });
      }
      case "set_access":
        return t("{edge} の線を「{access}」にする", {
          edge: edgeName(op.edge),
          access: t(ACCESS_LABEL[op.access] ?? String(op.access)),
        });
      case "remove_edge":
        return t("{edge} の線を外す", { edge: edgeName(op.edge) });
      case "add_edge": {
        const a = named.get(op.source)?.kind;
        const b = named.get(op.target)?.kind;
        const vars = { a: name(op.source), b: name(op.target) };
        return hasAccess(a, b) && op.access && ACCESS_LABEL[op.access]
          ? t("「{a}」から「{b}」へ線をつなぐ（{access}）", {
              ...vars,
              access: t(ACCESS_LABEL[op.access]),
            })
          : t("「{a}」から「{b}」へ線をつなぐ", vars);
      }
      case "move_into":
        return op.parent
          ? t("「{a}」を「{b}」の箱に入れる", { a: name(op.node), b: name(op.parent) })
          : t("「{a}」を箱の外に出す", { a: name(op.node) });
      case "add_node": {
        const known = op.kind in PARTS;
        const kind = known ? t(PARTS[op.kind as PartKind].name) : String(op.kind);
        const title = typeof op.title === "string" ? op.title.trim() : "";
        named.set(op.ref, { name: title || kind, kind: known ? (op.kind as PartKind) : undefined });
        const vars = { kind, a: title, b: op.parent ? name(op.parent) : "" };
        if (op.parent) {
          return title
            ? t("「{b}」の中に {kind}「{a}」を足す", vars)
            : t("「{b}」の中に {kind} を足す", vars);
        }
        return title ? t("{kind}「{a}」を足す", vars) : t("{kind} を足す", vars);
      }
      default:
        return t("知らない操作が入っています（{v}）。", {
          v: String(opName(op)),
        });
    }
  });
}

/** 提案が触る部品と線（乗ったときに光らせる）。 */
export function affected(p: Proposal, nodes: HNode[], edges: Edge[]): string[] {
  const ids = new Set<string>();
  const has = (id: unknown) => typeof id === "string" && nodes.some((n) => n.id === id);
  const add = (id: unknown) => {
    if (has(id)) ids.add(id as string);
  };
  for (const op of Array.isArray(p.ops) ? p.ops : []) {
    if (op?.op === "set_access" || op?.op === "remove_edge") {
      const e = edges.find((m) => m.id === op.edge);
      if (e) ids.add(e.id);
    } else if (op?.op === "add_edge") {
      add(op.source);
      add(op.target);
    } else if (op?.op === "set_prop" || op?.op === "move_into") {
      add(op.node);
      if (op.op === "move_into") add(op.parent);
    } else if (op?.op === "add_node") {
      add(op.parent);
    }
  }
  return [...ids];
}
