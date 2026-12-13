// 図から生成した結果を見る場所（画面の下）。読むだけで、編集は右の詳細パネルでする。
//
// 種類の違うものは場所を分ける：
// - コード：種類（部品・権限・配線）ごとに区切って並べる
// - 権限：「誰が・何に・何をできるか」を言葉で並べる
// - お知らせ：自動で補ったことと、まだコードに出ないもの
//
// 色は増やさない。種類は、位置・見出しの言葉・小さなアイコンで見分ける。

import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { create } from "zustand";
import { AiPanel, AskAi } from "./AiReview";
import {
  type Block,
  FORMATS,
  type Format,
  fileText,
  type Group,
  type Level,
  type Output,
  type UsageKey,
  useEstimateSettings,
  useFindings,
  useFormat,
  useOutput,
  useResources,
  VERBS,
  type Verb,
} from "./engine";
import { useLang, useT } from "./i18n";
import { ChevronIcon, CopyIcon, DownloadIcon, GroupIcon, SideIcon } from "./icons";
import { titleOf } from "./parts";
import { type Snap, useStore } from "./store";

const st = useStore.getState;

const GROUPS: Record<Group, string> = { part: "部品", permission: "権限", wiring: "配線" };
/** 英語では「A can … (to / from) B」と並べる。 */
const PREPOSITION: Partial<Record<Verb, string>> = { send: "to", receive: "from", stream: "from" };
/** 「A が B（を・へ・から）…する」の助詞。 */
const PARTICLE: Record<Verb, string> = {
  read: "を",
  write: "を",
  invoke: "を",
  send: "へ",
  receive: "から",
  stream: "から",
};
const HEIGHT = { init: 280, min: 160, bar: 36 };
const WIDTH = { init: 440, min: 320 };
/** 画面の端とのすきま（--aurora-space-sm）。 */
const GAP = 8;

type Side = "bottom" | "right";
const SIDE_KEY = "dock-side";
function savedSide(): Side {
  try {
    return localStorage.getItem(SIDE_KEY) === "right" ? "right" : "bottom";
  } catch {
    return "bottom";
  }
}

/** コードの欄の置き場所。上の帯のボタンも、置き場所に合わせて絵を変える。 */
export const useDockSide = create<{ side: Side }>(() => ({ side: savedSide() }));

/** 図の部品・線を選ぶ（コードや権限の行を押したとき）。 */
function select(ids: string[]) {
  const on = new Set(ids);
  st().setNodes((ns) =>
    ns.map((n) => (!!n.selected === on.has(n.id) ? n : { ...n, selected: on.has(n.id) })),
  );
  st().setEdges((es) =>
    es.map((e) => (!!e.selected === on.has(e.id) ? e : { ...e, selected: on.has(e.id) })),
  );
}
const glow = (ids: string[]) => useStore.setState({ glow: ids });

/** 1 行。キー・値・コメントを、濃淡だけで見分ける。 */
function Line({ no, text, lit }: { no: number; text: string; lit: boolean }) {
  // コメント（YAML と HCL は #、TypeScript は //）と、キー（YAML と TypeScript は「key:」、HCL は「key =」）
  const head = text.trimStart();
  const comment = head.startsWith("#") || head.startsWith("//");
  const m = comment ? null : /^(\s*(?:- )?)([A-Za-z0-9_]+|"[^"]+")(:| *=)( .*|)$/.exec(text);
  return (
    <div className={`ln ${lit ? "lit" : ""}`}>
      <span className="ln-no">{no}</span>
      <code className={comment ? "c-comment" : ""}>
        {m ? (
          <>
            {m[1]}
            <span className="c-key">
              {m[2]}
              {m[3] === ":" ? ":" : ""}
            </span>
            {m[3] === ":" ? "" : m[3]}
            {m[4]}
          </>
        ) : (
          text
        )}
      </code>
    </div>
  );
}

/** リソース 1 つぶんのかたまり。乗ると図の部品が光り、押すと選ぶ。 */
const BlockView = memo(function BlockView({
  text,
  start,
  owners,
  lit,
}: {
  text: string;
  start: number;
  owners: string;
  /** 光らせる行（かたまりの中での番号）。 */
  lit: string;
}) {
  const on = new Set(lit ? lit.split(",").map(Number) : []);
  const ids = owners.split("\n");
  return (
    // biome-ignore lint/a11y/useSemanticElements: 中に複数行のコードが入るので button にしない
    <div
      className="block"
      role="button"
      tabIndex={0}
      onPointerEnter={() => glow(ids)}
      onPointerLeave={() => glow([])}
      onClick={() => select(ids)}
      onKeyDown={(e) => {
        if (e.key === "Enter") select(ids);
      }}
    >
      {text.split("\n").map((line, i) => (
        <Line key={i} no={start + i + 1} text={line} lit={on.has(i)} />
      ))}
    </div>
  );
});

function Code({ out, picked }: { out: Output; picked: Set<string> }) {
  const t = useT();
  const lines = useMemo(() => out.code.split("\n"), [out.code]);
  const [closed, setClosed] = useState<Group[]>([]);
  const scroller = useRef<HTMLDivElement>(null);

  // 選ばれている部品・線から来た行
  const lit = useMemo(() => {
    const on = new Set<number>();
    const mark = (a: number, b: number) => {
      for (let i = a; i < b; i++) on.add(i);
    };
    for (const b of out.blocks) if (b.owners.some((o) => picked.has(o))) mark(b.start, b.end);
    for (const m of out.marks) if (picked.has(m.owner)) mark(m.start, m.end);
    return on;
  }, [out, picked]);
  const litIn = (group: Group) =>
    out.blocks.filter((b) => {
      if (b.group !== group) return false;
      for (let i = b.start; i < b.end; i++) if (lit.has(i)) return true;
      return false;
    }).length;

  // 選んだときだけ、該当する場所へ動かす（手でスクロールしたあとは、次に選ぶまで動かさない）
  const pickedKey = [...picked].join("\n");
  useLayoutEffect(() => {
    const first = out.sections.find((s) => [...lit].some((i) => i >= s.start && i < s.end));
    if (!first) return;
    setClosed((c) => c.filter((g) => !out.sections.some((s) => s.group === g && litIn(g) > 0)));
    requestAnimationFrame(() => {
      const el = scroller.current?.querySelector<HTMLElement>(".ln.lit");
      const box = scroller.current;
      if (!el || !box) return;
      const top = el.getBoundingClientRect().top - box.getBoundingClientRect().top + box.scrollTop;
      const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
      box.scrollTo({ top: Math.max(0, top - 64), behavior: calm ? "auto" : "smooth" });
    });
  }, [pickedKey]);

  const jump = (group: Group) => {
    setClosed((c) => c.filter((g) => g !== group));
    requestAnimationFrame(() => {
      const el = scroller.current?.querySelector<HTMLElement>(`[data-group="${group}"]`);
      const box = scroller.current;
      if (el && box) box.scrollTo({ top: el.offsetTop });
    });
  };

  if (!out.code) {
    return <p className="empty dock-empty">{t("部品を置くと、ここにコードが出ます。")}</p>;
  }

  // 頭（設定やパラメータ）と、尾（CDK の閉じかっこなど）。種類ごとのかたまりの外の行
  const head = out.sections.length ? Math.min(...out.sections.map((s) => s.start)) : lines.length;
  const tail = out.sections.length ? Math.max(...out.sections.map((s) => s.end)) : lines.length;
  return (
    <div className="code">
      <nav className="toc" aria-label={t("コードの目次")}>
        {out.sections.map((s) => {
          const n = litIn(s.group);
          return (
            <button type="button" key={s.group} onClick={() => jump(s.group)}>
              <GroupIcon group={s.group} />
              {t(GROUPS[s.group])}
              <small className={n ? "on" : ""}>{n ? t("{n} か所", { n }) : s.count}</small>
            </button>
          );
        })}
      </nav>
      <div className="code-scroll" ref={scroller}>
        <div className="code-head">
          {lines
            .slice(0, head)
            .map((line, i) => (line ? <Line key={i} no={i + 1} text={line} lit={false} /> : null))}
        </div>
        {out.sections.map((s) => {
          const shut = closed.includes(s.group);
          const blocks = out.blocks.filter((b) => b.group === s.group);
          return (
            <section key={s.group} data-group={s.group}>
              <button
                type="button"
                className="code-section"
                aria-expanded={!shut}
                onClick={() =>
                  setClosed((c) => (shut ? c.filter((g) => g !== s.group) : [...c, s.group]))
                }
              >
                <ChevronIcon open={!shut} />
                <GroupIcon group={s.group} />
                {t(GROUPS[s.group])}
                <small>{s.count}</small>
              </button>
              {!shut &&
                blocks.map((b: Block) => (
                  <BlockView
                    key={b.id}
                    text={lines.slice(b.start, b.end).join("\n")}
                    start={b.start}
                    owners={b.owners.join("\n")}
                    lit={Array.from({ length: b.end - b.start }, (_, i) => i)
                      .filter((i) => lit.has(b.start + i))
                      .join(",")}
                  />
                ))}
            </section>
          );
        })}
        {tail < lines.length && (
          <div className="code-head">
            {lines
              .slice(tail)
              .map((line, i) =>
                line ? <Line key={i} no={tail + i + 1} text={line} lit={false} /> : null,
              )}
          </div>
        )}
      </div>
    </div>
  );
}

/** コードを写す・ファイルに保存する。結果は、ボタンの横に短く出す（読み上げにも届く）。 */
function CodeActions({ out, format }: { out: Output; format: Format }) {
  const t = useT();
  const [said, setSaid] = useState<{ text: string; ok: boolean } | null>(null);
  const timer = useRef(0);
  const say = (text: string, ok: boolean) => {
    window.clearTimeout(timer.current);
    setSaid({ text, ok });
    timer.current = window.setTimeout(() => setSaid(null), 2000);
  };
  const text = () =>
    fileText(out, format, { adjusted: t("補ったこと"), pending: t("まだコードに出ないもの") });
  const info = FORMATS.find((f) => f.id === format) ?? FORMATS[0];
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text());
      say(t("コピーしました"), true);
    } catch {
      say(t("コピーできませんでした"), false);
    }
  };
  const save = () => {
    const url = URL.createObjectURL(new Blob([text()], { type: info.mime }));
    const a = Object.assign(document.createElement("a"), { href: url, download: info.file });
    a.click();
    URL.revokeObjectURL(url);
    say(t("{file} を保存しました", { file: info.file }), true);
  };
  return (
    <div className="code-actions">
      <span className={`code-said ${said && !said.ok ? "bad" : ""}`} role="status">
        {said?.text ?? ""}
      </span>
      <button
        type="button"
        className="dock-toggle"
        onClick={copy}
        disabled={!out.code}
        title={t("コードをコピー")}
        aria-label={t("コードをコピー")}
      >
        <CopyIcon done={said?.ok && said.text === t("コピーしました")} />
      </button>
      <button
        type="button"
        className="dock-toggle"
        onClick={save}
        disabled={!out.code}
        title={t("{file} として保存", { file: info.file })}
        aria-label={t("{file} として保存", { file: info.file })}
      >
        <DownloadIcon />
      </button>
    </div>
  );
}

function Permissions({ out, picked }: { out: Output; picked: Set<string> }) {
  const t = useT();
  const lang = useLang((s) => s.lang);
  // 部品の呼び名が変わったときだけ描き直す
  const names = useStore((s) => s.nodes.map((n) => `${n.id}\t${titleOf(n.data).title}`).join("\n"));
  const name = useMemo(() => {
    const table = new Map(names.split("\n").map((l) => l.split("\t") as [string, string]));
    return (id: string) => table.get(id) ?? id;
  }, [names]);
  const chips = (verbs: Verb[]) =>
    verbs.map((v) => (
      <span key={v} className="chip">
        {t(VERBS[v])}
      </span>
    ));
  if (out.permissions.length === 0) {
    return <p className="empty dock-empty">{t("線をつなぐと、ここに権限が出ます。")}</p>;
  }
  return (
    <ul className="perms">
      {out.permissions.map((p) => (
        <li key={p.edge}>
          <button
            type="button"
            className={picked.has(p.edge) ? "lit" : ""}
            title={p.actions.join("\n")}
            onPointerEnter={() => glow([p.edge])}
            onPointerLeave={() => glow([])}
            onClick={() => select([p.edge])}
          >
            <strong>{name(p.who)}</strong>
            {lang === "en" ? (
              <>
                <span className="perm-to">can</span>
                {chips(p.verbs)}
                {PREPOSITION[p.verbs[0]] && (
                  <span className="perm-to">{PREPOSITION[p.verbs[0]]}</span>
                )}
                <strong>{name(p.what)}</strong>
              </>
            ) : (
              <>
                <span className="perm-to">が</span>
                <strong>{name(p.what)}</strong>
                <span className="perm-to">{PARTICLE[p.verbs[0]]}</span>
                {chips(p.verbs)}
              </>
            )}
            <small>{t("{n} 個のアクション", { n: p.actions.length })}</small>
          </button>
        </li>
      ))}
    </ul>
  );
}

function Notices({ out }: { out: Output }) {
  const t = useT();
  const groups = [
    { kind: "adjusted", label: "補ったこと" },
    { kind: "pending", label: "まだコードに出ないもの" },
  ] as const;
  return (
    <aside className="notices" aria-label={t("お知らせ")}>
      {groups.map((g) => {
        const items = out.notices.filter((n) => n.kind === g.kind);
        if (items.length === 0) return null;
        return (
          <section key={g.kind}>
            <h3>{t(g.label)}</h3>
            {items.map((n) => (
              <button
                type="button"
                key={n.text}
                className={g.kind}
                onPointerEnter={() => glow(n.ids)}
                onPointerLeave={() => glow([])}
                onClick={() => select(n.ids)}
              >
                {n.text}
              </button>
            ))}
          </section>
        );
      })}
    </aside>
  );
}

/** 月額の表示（USD）。1 ドル未満は小数 2 桁、それ以上は整数。 */
const usd = (n: number) =>
  n === 0 ? "$0" : n < 1 ? `$${n.toFixed(2)}` : `$${Math.round(n).toLocaleString("en-US")}`;

const REGIONS = [
  ["ap-northeast-1", "東京"],
  ["us-east-1", "バージニア北部"],
] as const;
const LEVELS: [Level, string][] = [
  ["small", "少ない（月 10 万リクエスト）"],
  ["medium", "ふつう（月 100 万リクエスト）"],
  ["large", "多い（月 1000 万リクエスト）"],
];

/** 月額のおおよその見積もり。置いておくだけでかかるものと、使った分を分けて並べる。 */
const USAGE: [UsageKey, string][] = [
  ["requests", "月のリクエスト（回）"],
  ["stored", "ためるデータ（GB）"],
  ["transfer", "外へ送るデータ（GB／月）"],
  ["users", "月の利用者（人）"],
];

/** 部品ごとの想定の量を書きかえる（空にすると、全体の「使われ方」に戻る）。 */
function setUsage(id: string, key: UsageKey, text: string) {
  useStore.getState().setNodes((ns) =>
    ns.map((n) => {
      if (n.id !== id) return n;
      const usage = { ...(n.data.usage ?? {}) };
      const v = Number(text);
      if (text.trim() === "" || !Number.isFinite(v) || v < 0) delete usage[key];
      else usage[key] = v;
      return { ...n, data: { ...n.data, usage: Object.keys(usage).length ? usage : undefined } };
    }),
  );
}

function UsageFields({ id, usage }: { id: string; usage: Partial<Record<UsageKey, number>> }) {
  const t = useT();
  const own = useStore((s) => s.nodes.find((n) => n.id === id)?.data.usage);
  // 書いている間はまとめて、欄を離れたときに undo の 1 手にする
  const typing = useRef<Snap | null>(null);
  const keys = USAGE.filter(([k]) => usage[k] !== undefined);
  if (keys.length === 0) return null;
  return (
    <div className="cost-usage">
      {keys.map(([k, label]) => (
        <label key={k}>
          {t(label)}
          <input
            type="number"
            min={0}
            value={own?.[k] ?? ""}
            placeholder={String(usage[k])}
            onFocus={() => {
              typing.current = useStore.getState().snap();
            }}
            onChange={(e) => setUsage(id, k, e.target.value)}
            onBlur={() => {
              if (typing.current) useStore.getState().commit(typing.current);
              typing.current = null;
            }}
          />
        </label>
      ))}
    </div>
  );
}

function Cost({ out, picked }: { out: Output; picked: Set<string> }) {
  const t = useT();
  const e = out.estimate;
  const { region, level, jpy } = useEstimateSettings();
  const set = useEstimateSettings.setState;
  if (e.items.length === 0) {
    return (
      <p className="empty dock-empty">{t("AWS の部品を置くと、ここに月額の目安が出ます。")}</p>
    );
  }
  const yen = (n: number) => (jpy ? `¥${Math.round(n * jpy).toLocaleString("ja-JP")}` : "");
  const groups = [
    { fixed: true, label: "置いておくだけでかかる" },
    { fixed: false, label: "使った分" },
  ];
  return (
    <div className="cost">
      <div className="cost-head">
        <div className="cost-total">
          <strong>{usd(e.total)}</strong>
          <span>{t("／月（目安）")}</span>
          {jpy ? <span className="cost-yen">{t("約 {y}", { y: yen(e.total) })}</span> : null}
        </div>
        <p className="cost-split">
          {t("固定 {a}・使った分 {b}", { a: usd(e.fixed), b: usd(e.total - e.fixed) })}
          {e.unknown > 0 && ` ・ ${t("金額を出せない部品 {n} つ", { n: e.unknown })}`}
        </p>
        <div className="cost-settings">
          <label>
            {t("地域")}
            <select value={region} onChange={(ev) => set({ region: ev.target.value })}>
              {REGIONS.map(([id, label]) => (
                <option key={id} value={id}>
                  {t(label)}
                </option>
              ))}
            </select>
          </label>
          <label>
            {t("使われ方")}
            <select value={level} onChange={(ev) => set({ level: ev.target.value as Level })}>
              {LEVELS.map(([id, label]) => (
                <option key={id} value={id}>
                  {t(label)}
                </option>
              ))}
            </select>
          </label>
          <label>
            {t("円でも見る：1 ドル")}
            <input
              type="number"
              min={1}
              className="cost-rate"
              value={jpy ?? ""}
              placeholder={t("円")}
              onChange={(ev) => {
                const v = Number(ev.target.value);
                set({ jpy: ev.target.value && v > 0 ? v : undefined });
              }}
            />
            {t("円")}
          </label>
        </div>
        <p className="cost-note">
          {t("オンデマンドの単価で、無料枠と税は引いていません。")}
          {e.date && ` ${t("価格表：{d}", { d: e.date })}`}{" "}
          {t("部品を押すと、その部品だけ想定の量を変えられます。")}
        </p>
      </div>
      <div className="cost-list">
        {groups.map((g) => {
          const items = e.items.filter((i) => i.fixed === g.fixed);
          if (items.length === 0) return null;
          return (
            <section key={g.label}>
              <h3>{t(g.label)}</h3>
              <ul>
                {items.map((i) => (
                  <li key={i.id}>
                    <button
                      type="button"
                      onPointerEnter={() => glow([i.id])}
                      onPointerLeave={() => glow([])}
                      onClick={() => select([i.id])}
                    >
                      <span className="cost-name">{i.title}</span>
                      <span className="cost-detail">{i.detail}</span>
                      <span className="cost-amount">
                        {i.monthly === null ? t("不明") : usd(i.monthly)}
                        {jpy && i.monthly !== null ? <small>{yen(i.monthly)}</small> : null}
                      </span>
                    </button>
                    {picked.has(i.id) && <UsageFields id={i.id} usage={i.usage} />}
                  </li>
                ))}
              </ul>
            </section>
          );
        })}
      </div>
    </div>
  );
}

/** 書き出したファイルを Checkov で調べる手順（いま選んでいる形式のもの）。 */
const CHECKOV: Record<Format, string[]> = {
  cfn: ["checkov -f template.yaml"],
  cdk: ["npx cdk synth", "checkov -f cdk.out/AppStack.template.json"],
  terraform: ["checkov -f main.tf"],
};

function Checkov() {
  const t = useT();
  const format = useFormat((s) => s.format);
  return (
    <section className="checkov">
      <h3>{t("もっと詳しく調べる（Checkov）")}</h3>
      <p>
        {t(
          "ここでは、図から分かる危険だけを見ています。保存したコードを Checkov（無料の検査ツール）にかけると、数百のルールで調べられます。",
        )}
      </p>
      <pre>
        <code>{["pip install checkov", ...CHECKOV[format]].join("\n")}</code>
      </pre>
    </section>
  );
}

/** 危険箇所の一覧。危険と注意を分けて並べ、押すと図の部品を選ぶ。 */
function Risks({ out }: { out: Output }) {
  const t = useT();
  if (out.findings.length === 0) {
    return (
      <div className="risk-list">
        <AiPanel out={out} />
        <p className="empty">{t("危険な組み方は見つかっていません。")}</p>
        <Checkov />
      </div>
    );
  }
  const levels = [
    { level: "danger", label: "危険" },
    { level: "caution", label: "注意" },
  ] as const;
  return (
    <div className="risk-list">
      <AiPanel out={out} />
      {levels.map((g) => {
        const items = out.findings.filter((f) => f.level === g.level);
        if (items.length === 0) return null;
        return (
          <section key={g.level}>
            <h3>
              {t(g.label)} <small>{items.length}</small>
            </h3>
            <ul>
              {items.map((f) => (
                <li key={`${f.rule}|${f.ids[0]}`}>
                  <button
                    type="button"
                    className={`risk ${f.level}`}
                    onPointerEnter={() => glow(f.ids)}
                    onPointerLeave={() => glow([])}
                    onClick={() => select([f.ids[0]])}
                  >
                    <strong>
                      <span className={`risk-mark ${f.level}`} aria-hidden="true">
                        !
                      </span>
                      {f.title}
                    </strong>
                    <span>{f.why}</span>
                    <span className="risk-fix">{f.fix}</span>
                  </button>
                  <AskAi f={f} />
                </li>
              ))}
            </ul>
          </section>
        );
      })}
      <Checkov />
    </div>
  );
}

/**
 * hidden のときは見えなくするだけで、画面からは外さない。
 * チェックの結果（図を赤く光らせる元）や AI の提案は、ここが配り、持っているため。
 */
export function Dock({ hidden = false }: { hidden?: boolean }) {
  const t = useT();
  const out = useOutput();
  useEffect(() => {
    useFindings.setState({ list: out.findings });
    useResources.setState({ list: out.resources });
  }, [out.findings, out.resources]);
  const side = useDockSide((s) => s.side);
  // 下に置いていて画面が低いときは、畳んだ状態で始める
  const [open, setOpen] = useState(() => savedSide() === "right" || window.innerHeight >= 820);
  const [height, setHeight] = useState(HEIGHT.init);
  const [width, setWidth] = useState(WIDTH.init);
  const right = side === "right";
  const moveTo = (next: Side) => {
    useDockSide.setState({ side: next });
    try {
      localStorage.setItem(SIDE_KEY, next);
    } catch {
      // 保存できなくても、場所は変えられる
    }
  };
  const [tab, setTab] = useState<"code" | "perm" | "risk" | "cost">("code");
  const [showNotices, setShowNotices] = useState(false);
  const pickedKey = useStore((s) =>
    [
      ...s.nodes.filter((n) => n.selected).map((n) => n.id),
      ...s.edges.filter((e) => e.selected).map((e) => e.id),
    ].join("\n"),
  );
  const picked = useMemo(() => new Set(pickedKey ? pickedKey.split("\n") : []), [pickedKey]);
  const count = out.code ? out.code.split("\n").length : 0;
  const format = useFormat((s) => s.format);
  const adjusted = out.notices.filter((n) => n.kind === "adjusted").length;
  const pending = out.notices.length - adjusted;

  // ドックのぶん、キャンバスと左右のパネルを縮める。右に置いて開いているときは、右を空ける
  const tall = right && open;
  const shown = open ? height : HEIGHT.bar;
  useEffect(() => {
    const root = document.documentElement.style;
    root.setProperty("--dock-h", hidden || tall ? "0px" : `${shown}px`);
    root.setProperty("--dock-w", !hidden && tall ? `${width + 2 * GAP}px` : "0px");
  }, [hidden, shown, tall, width]);

  const resize = (e: React.PointerEvent<HTMLDivElement>) => {
    const from = { x: e.clientX, y: e.clientY, h: height, w: width };
    const move = (m: PointerEvent) => {
      if (right) {
        const max = Math.round(window.innerWidth * 0.5);
        setWidth(Math.min(max, Math.max(WIDTH.min, from.w + from.x - m.clientX)));
        return;
      }
      const max = Math.round(window.innerHeight * 0.55);
      setHeight(Math.min(max, Math.max(HEIGHT.min, from.h + from.y - m.clientY)));
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  return (
    <section
      className={`dock ${open ? "" : "shut"} ${right ? "right" : ""} ${hidden ? "gone" : ""}`}
      style={right ? { width, height: open ? undefined : HEIGHT.bar } : { height: shown }}
      aria-label={t("生成結果")}
    >
      {open && <div className="dock-grip" onPointerDown={resize} />}
      <header className="dock-bar">
        <div className="tabs" role="tablist">
          {(
            [
              ["code", "コード"],
              ["perm", "権限"],
              ["risk", "チェック"],
              ["cost", "料金"],
            ] as const
          ).map(([id, label]) => (
            <button
              type="button"
              role="tab"
              key={id}
              aria-selected={open && tab === id}
              onClick={() => {
                setTab(id);
                setOpen(true);
              }}
            >
              {t(label)}
              {id === "perm" && <small>{out.permissions.length}</small>}
              {id === "cost" && out.estimate.items.length > 0 && (
                <small>{usd(out.estimate.total)}</small>
              )}
              {id === "risk" && (
                <small className={out.findings.some((f) => f.level === "danger") ? "danger" : ""}>
                  {out.findings.length}
                </small>
              )}
            </button>
          ))}
        </div>
        {/* 行数が変わると、いちど光る（畳んでいても、反映されたことが分かる） */}
        <span className="dock-count" key={count}>
          {FORMATS.find((f) => f.id === format)?.name} {t("{n} 行", { n: count })}
        </span>
        <span className="dock-space" />
        {out.notices.length > 0 && (
          <button
            type="button"
            className="notice-chip"
            aria-pressed={open && showNotices}
            onClick={() => {
              setShowNotices(!(open && showNotices));
              setOpen(true);
            }}
          >
            {[adjusted && `${t("補ったこと")} ${adjusted}`, pending && `${t("未対応")} ${pending}`]
              .filter(Boolean)
              .join(t("・"))}
          </button>
        )}
        {open && tab === "code" && (
          <div className="formats">
            {FORMATS.map((f) => (
              <button
                type="button"
                key={f.id}
                aria-pressed={format === f.id}
                onClick={() => useFormat.setState({ format: f.id })}
              >
                {f.label}
              </button>
            ))}
          </div>
        )}
        {open && tab === "code" && <CodeActions out={out} format={format} />}
        <button
          type="button"
          className="dock-toggle"
          onClick={() => moveTo(right ? "bottom" : "right")}
          title={t(right ? "下に置く" : "右に置く")}
          aria-label={t(right ? "生成結果を下に置く" : "生成結果を右に置く")}
        >
          <SideIcon side={right ? "bottom" : "right"} />
        </button>
        <button
          type="button"
          className="dock-toggle"
          onClick={() => setOpen(!open)}
          title={t(open ? "畳む" : "開く")}
          aria-label={t(open ? "生成結果を畳む" : "生成結果を開く")}
        >
          <ChevronIcon open={open} />
        </button>
      </header>
      {open && (
        <div className="dock-body">
          {tab === "code" ? (
            <Code out={out} picked={picked} />
          ) : tab === "perm" ? (
            <Permissions out={out} picked={picked} />
          ) : tab === "risk" ? (
            <Risks out={out} />
          ) : (
            <Cost out={out} picked={picked} />
          )}
          {showNotices && out.notices.length > 0 && <Notices out={out} />}
        </div>
      )}
    </section>
  );
}
