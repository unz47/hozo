import {
  Background,
  BackgroundVariant,
  type Connection,
  type Edge,
  type OnConnectEnd,
  type OnEdgesChange,
  ReactFlow,
  useReactFlow,
} from "@xyflow/react";
import { useCallback, useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { Dock, useDockSide } from "./Dock";
import {
  diagramText,
  fetchExample,
  readDiagram,
  rememberDiagram,
  rememberedDiagram,
  replaceDiagram,
  takeExampleName,
} from "./diagram";
import { engineTiming } from "./engine";
import { Feedback } from "./Feedback";
import { absOf, sizeOf } from "./geometry";
import { useLang, useT } from "./i18n";
import {
  ChevronIcon,
  DownloadIcon,
  EraserIcon,
  MoonIcon,
  OpenIcon,
  PanelIcon,
  PartIcon,
  PenIcon,
  RedoIcon,
  SearchIcon,
  SoundOffIcon,
  SoundOnIcon,
  SunIcon,
  UndoIcon,
} from "./icons";
import { ContextMenu, type MenuItem, openMenu } from "./Menu";
import { NewDiagram } from "./NewDiagram";
import { BoxNode, CordEdge, CordLine, NoteNode, PieceNode, Retract } from "./nodes";
import { Pane } from "./Pane";
import { InkLayer, PenPad } from "./Pen";
import { canConnect, GROUPS, PARTS, type PartKind } from "./parts";
import { perf } from "./perf";
import { findParts } from "./search";
import { knock, setMuted, unlockAudio } from "./sound";
import { type HNode, makeNode, ordered, type Snap, useStore } from "./store";
import { tidy } from "./tidy";
import { tuning } from "./tuning";
import { useDrag } from "./useDrag";

const nodeTypes = { piece: PieceNode, box: BoxNode, note: NoteNode };
const edgeTypes = { cord: CordEdge };

// 計測と調整のための出入口（試作のあいだだけ）
Object.assign(window, { __hozo: { store: useStore, perf, tuning, engine: engineTiming } });

const st = useStore.getState;
let serial = 100;

// 前に開いていた図を戻し、このあとの変更をブラウザに覚えていく（計測用の ?n= のときは戻さない）
if (!new URLSearchParams(location.search).has("n")) {
  const saved = rememberedDiagram();
  if (saved) {
    useStore.setState({ nodes: saved.nodes, edges: saved.edges as Edge[], ink: saved.ink ?? [] });
  }
}
rememberDiagram();
// ?example=<名前> の見本は、画面ができてから読む（前の図には undo で戻れる）
let pendingExample = takeExampleName();

/** まだ使われていない部品の ID。 */
function freshId(kind: PartKind) {
  const taken = new Set(st().nodes.map((n) => n.id));
  let id = `${kind}-${++serial}`;
  while (taken.has(id)) id = `${kind}-${++serial}`;
  return id;
}

type Theme = "dark" | "light";
const prefersDark = matchMedia("(prefers-color-scheme: dark)");

export function App() {
  const nodes = useStore((s) => s.nodes);
  const edges = useStore((s) => s.edges);
  const canUndo = useStore((s) => s.past.length > 0);
  const canRedo = useStore((s) => s.future.length > 0);
  // 配色はシステムの設定に合わせる。ボタンで切り替えたときだけ、その場かぎりで上書きする
  const [system, setSystem] = useState<Theme>(() => (prefersDark.matches ? "dark" : "light"));
  const [override, setOverride] = useState<Theme | null>(null);
  const theme = override ?? system;
  const toast = useStore((s) => s.toast);
  const muted = useStore((s) => s.muted);
  const pen = useStore((s) => s.pen);
  const eraser = useStore((s) => s.pen && s.eraser);
  const inked = useStore((s) => s.ink.length > 0);
  const drag = useDrag();
  const flow = useReactFlow<HNode, Edge>();
  const beforeDelete = useRef<Snap | null>(null);

  const kindOf = useCallback(
    (id: string | null) => st().nodes.find((n) => n.id === id)?.data.kind,
    [],
  );

  const onEdgesChange: OnEdgesChange = useCallback(
    (changes) => st().setEdges((es) => changes.applyTo(es)),
    [],
  );

  // 栓から線を引いて、相手の穴につなぐ
  const isValidConnection = useCallback(
    (c: Edge | Connection) => {
      const a = kindOf(c.source);
      const b = kindOf(c.target);
      return !!a && !!b && c.source !== c.target && canConnect(a, b).ok;
    },
    [kindOf],
  );
  const onConnect = useCallback((c: Connection) => {
    if (st().edges.some((e) => e.source === c.source && e.target === c.target)) return;
    const before = st().snap();
    st().setEdges((es) => [
      ...es,
      { id: `${c.source}>${c.target}`, source: c.source, target: c.target, type: "cord" },
    ]);
    st().commit(before);
    st().play([c.source, c.target], "pop");
    knock("snap");
  }, []);
  const onConnectEnd: OnConnectEnd = useCallback(
    (_e, state) => {
      if (state.isValid || !state.fromNode || !state.from || !state.to) return;
      // はまらなかった線は、手元へ巻き戻す
      const rejected =
        state.isValid === false && !!state.toNode && state.toNode.id !== state.fromNode.id;
      useStore.setState((s) => ({
        retract: { from: state.from, to: state.to, shake: rejected, n: (s.retract?.n ?? 0) + 1 },
      }));
      if (!rejected || !state.toNode || !state.fromHandle) return;
      const from = kindOf(state.fromNode.id);
      const to = kindOf(state.toNode.id);
      if (!from || !to) return;
      const v = state.fromHandle.type === "source" ? canConnect(from, to) : canConnect(to, from);
      if (v.ok) return;
      st().play([state.fromNode.id], "shake");
      knock("reject");
      st().say(`${v.why} ${v.fix}`, "no");
    },
    [kindOf],
  );

  const undo = useCallback(() => {
    drag.flush();
    if (!st().past.length) return;
    st().undo();
    knock("place");
  }, [drag]);
  const redo = useCallback(() => {
    drag.flush();
    if (!st().future.length) return;
    st().redo();
    knock("place");
  }, [drag]);

  /** 図の全体を、上の帯・左の部品箱・コードの欄に隠れないところに収める。 */
  const fitVisible = (duration: number) => {
    const pane = document.querySelector(".react-flow")?.getBoundingClientRect();
    const r = (sel: string) => document.querySelector(sel)?.getBoundingClientRect();
    const bar = r(".bar");
    const tray = r(".tray");
    const dock = r(".dock:not(.gone)");
    const side = document.querySelector(".dock.right:not(.gone)") !== null;
    const gap = 24;
    if (!pane) return flow.fitView({ padding: 0.2, duration });
    const px = (v: number) => `${Math.max(gap, Math.round(v + gap))}px` as const;
    flow.fitView({
      duration,
      padding: {
        top: px(bar ? bar.bottom - pane.top : 0),
        left: px(tray ? tray.right - pane.left : 0),
        right: px(dock && side ? pane.right - dock.left : 0),
        bottom: px(dock && !side ? pane.bottom - dock.top : 0),
      },
    });
  };

  /** 図を整える。箱の ID を渡せば、その箱の中だけ。 */
  const tidyUp = (scope?: string) => {
    drag.flush();
    const moved = tidy(scope);
    if (moved === false) st().say(t("もう整っています。"), "info");
    if (!moved) return;
    knock("place");
    if (!scope) setTimeout(() => fitVisible(400), 380);
  };

  // ペンと消しゴムは持ちかえる。持っているほうをもう一度押すと置く
  const togglePen = () => {
    drag.flush();
    const { pen, eraser } = st();
    useStore.setState({ pen: !pen || eraser, eraser: false });
    if (!pen) {
      st().say(
        t(
          "部品から部品へなぞるとつながり、囲むと箱になります。書きこみは、消しゴムでなぞると消えます。",
        ),
        "info",
      );
    }
  };
  const toggleEraser = () => {
    drag.flush();
    const on = !(st().pen && st().eraser);
    useStore.setState({ pen: on, eraser: on });
  };
  const clearInk = () => {
    const before = st().snap();
    useStore.setState({ ink: [] });
    st().commit(before);
    knock("place");
    st().say(t("書きこみをすべて消しました（元に戻すで戻せます）。"), "info");
  };

  // 右クリックのメニューの項目。押したもの（何もないところ・箱・部品・線）で変える
  const paneItems = (): MenuItem[] => [
    { label: t("図を整える"), run: () => tidyUp() },
    { label: t("全体を表示"), run: () => fitVisible(300) },
    null,
    { label: t(st().pen && !st().eraser ? "ペンを置く" : "ペンで描く"), run: togglePen },
    ...(st().ink.length
      ? [
          {
            label: t(st().pen && st().eraser ? "消しゴムを置く" : "消しゴムで消す"),
            run: toggleEraser,
          },
          null,
          { label: t("書きこみをすべて消す"), run: clearInk },
        ]
      : []),
  ];
  const nodeItems = (node: HNode): MenuItem[] => {
    // 選んでいる部品の上で開いたら、選んでいるものすべてが相手
    const picked = node.selected ? st().nodes.filter((n) => n.selected) : [node];
    const remove: MenuItem = {
      label: t(picked.length > 1 ? "選んだものを削除" : "削除"),
      hint: "⌫",
      keys: "Backspace",
      run: () => flow.deleteElements({ nodes: picked }),
    };
    if (node.type !== "box" || picked.length > 1) return [remove];
    return [
      { label: t("この箱の中を整える"), run: () => tidyUp(node.id) },
      { label: t("図全体を整える"), run: () => tidyUp() },
      null,
      remove,
    ];
  };
  const menuAt = (e: React.MouseEvent | MouseEvent, items: MenuItem[]) => {
    e.preventDefault();
    drag.flush();
    openMenu({ x: e.clientX, y: e.clientY, items });
  };
  // キーボード（Shift+F10・メニューキー）では、選んでいるものか、キャンバスのまんなかで開く
  const searchKey = useRef(() => {});
  const menuKey = useRef(() => {});
  menuKey.current = () => {
    const pane = document.querySelector(".react-flow")?.getBoundingClientRect();
    const picked = st().nodes.filter((n) => n.selected);
    openMenu({
      x: pane ? pane.left + pane.width / 2 : innerWidth / 2,
      y: pane ? pane.top + pane.height / 2 : innerHeight / 2,
      items: picked.length ? nodeItems(picked[0]) : paneItems(),
    });
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && st().pen) {
        useStore.setState({ pen: false, eraser: false });
        return;
      }
      // 「/」で部品の検索へ（部品の一覧を隠していれば出す）
      if (e.key === "/" && !e.metaKey && !e.ctrlKey && !e.altKey) {
        const el = e.target as HTMLElement;
        if (el.matches("textarea, input, select, [contenteditable]")) return;
        e.preventDefault();
        searchKey.current();
        return;
      }
      if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
        const el = e.target as HTMLElement;
        if (el.matches("textarea, input, select, .ctx *")) return;
        e.preventDefault();
        menuKey.current();
        return;
      }
      if (!(e.metaKey || e.ctrlKey)) return;
      // 文字を打っている欄では、その欄の中の取り消しにまかせる
      const el = e.target as HTMLElement;
      if (el.matches("textarea, input:not([type=checkbox])")) return;
      const k = e.key.toLowerCase();
      if (k === "z" && !e.shiftKey) undo();
      else if ((k === "z" && e.shiftKey) || k === "y") redo();
      else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [undo, redo]);

  const addPart = (kind: PartKind) => {
    drag.flush();
    const before = st().snap();
    // 画面に見えている範囲で、ほかの部品に重ならない最初の場所に置く
    const pane = document.querySelector(".react-flow")?.getBoundingClientRect();
    const node = makeNode(kind, freshId(kind), 0, 0);
    const size = sizeOf(node);
    const zoom = flow.getZoom();
    // 部品の一覧を隠していれば、そのぶん広く使う（右に置いたコードの欄は、キャンバスの外）
    const left = hidden.left ? 36 : 260;
    const right = 300;
    const from = flow.screenToFlowPosition({
      x: (pane?.left ?? 0) + left,
      y: (pane?.top ?? 0) + 92,
    });
    const cols = Math.max(
      1,
      Math.floor((((pane?.width ?? 1200) - left - right) / zoom + 24) / (size.w + 24)),
    );
    const taken = st().nodes.map((n) => ({ ...absOf(st().nodes, n.id), ...sizeOf(n) }));
    const free = (x: number, y: number) =>
      taken.every(
        (t) =>
          x + size.w + 12 <= t.x ||
          t.x + t.w + 12 <= x ||
          y + size.h + 12 <= t.y ||
          t.y + t.h + 12 <= y,
      );
    let at = { x: from.x, y: from.y };
    search: for (let row = 0; row < 40; row++) {
      for (let col = 0; col < cols; col++) {
        const x = from.x + col * (size.w + 24);
        const y = from.y + row * 48;
        if (free(x, y)) {
          at = { x, y };
          break search;
        }
      }
    }
    const id = node.id;
    node.position = { x: Math.round(at.x), y: Math.round(at.y) };
    st().setNodes((ns) => ordered([...ns, node]));
    st().commit(before);
    st().play([id], "drop");
    knock("place");
  };

  useEffect(() => {
    const onChange = () => {
      setSystem(prefersDark.matches ? "dark" : "light");
      setOverride(null);
    };
    prefersDark.addEventListener("change", onChange);
    return () => prefersDark.removeEventListener("change", onChange);
  }, []);
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
  }, [theme]);
  const toggleTheme = () => {
    const next = theme === "dark" ? "light" : "dark";
    setOverride(next === system ? null : next);
  };

  const t = useT();
  const lang = useLang((s) => s.lang);
  const setLang = useLang((s) => s.setLang);

  // 部品の一覧は、分類ごとに畳める。畳んだ分類は覚えておく
  // 左（部品の一覧）と右（コードの欄）のパネルを隠す。次に開いたときも覚えておく
  const [hidden, setHidden] = useState<{ left: boolean; right: boolean }>(() => {
    try {
      const saved = JSON.parse(localStorage.getItem("panels-hidden") ?? "{}");
      return { left: saved.left === true, right: saved.right === true };
    } catch {
      return { left: false, right: false };
    }
  });
  // 部品の検索。打っているあいだは、まとまりを閉じていても、合う部品だけを並べる
  const [query, setQuery] = useState("");
  const found = query.trim() ? findParts(query) : null;
  const searchBox = useRef<HTMLInputElement>(null);
  const dockSide = useDockSide((s) => s.side);
  const togglePanel = (side: "left" | "right") => {
    const next = { ...hidden, [side]: !hidden[side] };
    setHidden(next);
    try {
      localStorage.setItem("panels-hidden", JSON.stringify(next));
    } catch {
      // 保存できなくても、隠すことはできる
    }
  };

  const [shut, setShut] = useState<string[]>(() => {
    try {
      const saved = JSON.parse(localStorage.getItem("tray-shut") ?? "[]");
      return Array.isArray(saved) ? saved.map(String) : [];
    } catch {
      return [];
    }
  });
  searchKey.current = () => {
    // 隠していた一覧を先に出してから、欄に移る
    if (hidden.left) flushSync(() => togglePanel("left"));
    searchBox.current?.focus();
    searchBox.current?.select();
  };
  const toggleGroup = (label: string) => {
    const next = shut.includes(label) ? shut.filter((l) => l !== label) : [...shut, label];
    setShut(next);
    try {
      localStorage.setItem("tray-shut", JSON.stringify(next));
    } catch {
      // 保存できなくても、畳むことはできる
    }
  };

  // 図のファイル
  const picker = useRef<HTMLInputElement>(null);
  const saveDiagram = () => {
    const url = URL.createObjectURL(new Blob([diagramText()], { type: "application/json" }));
    const a = Object.assign(document.createElement("a"), { href: url, download: "diagram.json" });
    a.click();
    URL.revokeObjectURL(url);
    st().say(t("図を diagram.json に保存しました"), "ok");
  };
  const openDiagram = async (file: File) => {
    const read = readDiagram(await file.text());
    if ("error" in read) {
      st().say(`${t("図を開けませんでした")}：${t(read.error)}`, "no");
      return;
    }
    drag.flush();
    replaceDiagram(read);
    requestAnimationFrame(() => fitVisible(300));
    st().say(t("{name} を開きました", { name: file.name }), "ok");
  };
  useEffect(() => {
    const name = pendingExample;
    pendingExample = null;
    if (!name) return;
    fetchExample(name).then((read) => {
      if ("error" in read) {
        st().say(`${t("図を開けませんでした")}：${t(read.error)}`, "no");
        return;
      }
      openPreset(read, name);
    });
  });
  // 見本の図を開く（?example= と、新しい図の窓から）
  const openPreset = (read: Snap, name: string) => {
    drag.flush();
    replaceDiagram(read);
    requestAnimationFrame(() => fitVisible(300));
    st().say(t("{name} を開きました（元に戻すで戻せます）", { name }), "ok");
  };
  const newDiagram = () => {
    drag.flush();
    replaceDiagram({ nodes: [], edges: [] });
    st().say(t("新しい図にしました（元に戻すで戻せます）"), "info");
  };

  const toggleMute = () => {
    const m = !st().muted;
    useStore.setState({ muted: m });
    setMuted(m);
  };

  return (
    <div className="app" onPointerDownCapture={unlockAudio}>
      <header className="bar">
        <h1>Hozo</h1>
        <span className="badge">prototype</span>
        <div className="bar-actions">
          <NewDiagram onBlank={newDiagram} onPreset={openPreset} />
          <button
            type="button"
            onClick={() => picker.current?.click()}
            title={t("図のファイルを開く")}
            aria-label={t("図のファイルを開く")}
          >
            <OpenIcon />
          </button>
          <input
            ref={picker}
            type="file"
            accept=".json,application/json"
            hidden
            onChange={(e) => {
              const file = e.target.files?.[0];
              e.target.value = "";
              if (file) openDiagram(file);
            }}
          />
          <button
            type="button"
            onClick={saveDiagram}
            title={t("図をファイルに保存")}
            aria-label={t("図をファイルに保存")}
          >
            <DownloadIcon />
          </button>
          <span className="sep" />
          <button
            type="button"
            onClick={undo}
            disabled={!canUndo}
            title={t("元に戻す（⌘Z）")}
            aria-label={t("元に戻す")}
          >
            <UndoIcon />
          </button>
          <button
            type="button"
            onClick={redo}
            disabled={!canRedo}
            title={t("やり直す（⇧⌘Z）")}
            aria-label={t("やり直す")}
          >
            <RedoIcon />
          </button>
          <button
            type="button"
            onClick={togglePen}
            aria-pressed={pen && !eraser}
            title={t(
              pen && !eraser
                ? "ペンを置く（Esc）"
                : "ペン（なぞってつなぐ・囲んで箱にする・書きこむ）",
            )}
            aria-label={t("ペン")}
          >
            <PenIcon />
          </button>
          <button
            type="button"
            onClick={toggleEraser}
            aria-pressed={eraser}
            disabled={!inked && !eraser}
            title={t(
              eraser
                ? "消しゴムを置く（Esc）"
                : inked
                  ? "消しゴム（なぞった書きこみを消す）"
                  : "消しゴム（消す書きこみがありません）",
            )}
            aria-label={t("消しゴム")}
          >
            <EraserIcon />
          </button>
          <span className="sep" />
          <button
            type="button"
            onClick={() => togglePanel("left")}
            aria-pressed={!hidden.left}
            title={t(hidden.left ? "部品の一覧を出す" : "部品の一覧を隠す")}
            aria-label={t("部品の一覧")}
          >
            <PanelIcon side="left" shown={!hidden.left} />
          </button>
          <button
            type="button"
            onClick={() => togglePanel("right")}
            aria-pressed={!hidden.right}
            title={t(hidden.right ? "コードの欄を出す" : "コードの欄を隠す")}
            aria-label={t("コードの欄")}
          >
            <PanelIcon side={dockSide} shown={!hidden.right} />
          </button>
          <span className="sep" />
          <Feedback />
          <button
            type="button"
            onClick={toggleMute}
            title={t(muted ? "音を出す" : "音を消す")}
            aria-label={t(muted ? "音を出す" : "音を消す")}
          >
            {muted ? <SoundOffIcon /> : <SoundOnIcon />}
          </button>
          <button
            type="button"
            onClick={toggleTheme}
            title={t(theme === "dark" ? "ライトモードにする" : "ダークモードにする")}
            aria-label={t(theme === "dark" ? "ライトモードにする" : "ダークモードにする")}
          >
            {theme === "dark" ? <SunIcon /> : <MoonIcon />}
          </button>
          {/* 切り替える先の言葉で書く */}
          <button
            type="button"
            className="lang"
            lang={lang === "ja" ? "en" : "ja"}
            onClick={() => setLang(lang === "ja" ? "en" : "ja")}
            title={lang === "ja" ? "Switch to English" : "日本語にする"}
            aria-label={lang === "ja" ? "Switch to English" : "日本語にする"}
          >
            {lang === "ja" ? "EN" : "JA"}
          </button>
        </div>
      </header>

      {!hidden.left && (
        <aside className="tray">
          <search className="tray-search">
            <SearchIcon />
            <input
              ref={searchBox}
              type="search"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => {
                // Enter でいちばん合う部品を置く。Esc で言葉を消す（空なら欄から出る）
                if (e.key === "Enter" && found?.[0]) {
                  e.preventDefault();
                  addPart(found[0]);
                } else if (e.key === "Escape") {
                  e.preventDefault();
                  if (query) setQuery("");
                  else e.currentTarget.blur();
                } else if (e.key === "ArrowDown") {
                  e.preventDefault();
                  e.currentTarget
                    .closest(".tray")
                    ?.querySelector<HTMLButtonElement>(".tray-item")
                    ?.focus();
                }
              }}
              placeholder={t("部品をさがす")}
              aria-label={t("部品をさがす")}
              aria-keyshortcuts="/"
              autoComplete="off"
              spellCheck={false}
            />
            <kbd>/</kbd>
          </search>
          {found && (
            <section aria-live="polite">
              {found.length === 0 && <p className="tray-empty">{t("合う部品がありません")}</p>}
              {found.map((kind) => (
                <button
                  type="button"
                  key={kind}
                  className="tray-item"
                  onClick={() => addPart(kind)}
                >
                  <PartIcon kind={kind} size={24} />
                  <strong>{t(PARTS[kind].name)}</strong>
                  <small>{t(PARTS[kind].sub)}</small>
                </button>
              ))}
            </section>
          )}
          {!found &&
            GROUPS.map((group) => {
              const open = !shut.includes(group.label);
              return (
                <section key={group.label}>
                  <h2>
                    <button
                      type="button"
                      className="tray-group"
                      aria-expanded={open}
                      onClick={() => toggleGroup(group.label)}
                    >
                      <ChevronIcon open={open} />
                      {t(group.label)}
                      <small>{group.kinds.length}</small>
                    </button>
                  </h2>
                  {open &&
                    group.kinds.map((kind) => (
                      <button
                        type="button"
                        key={kind}
                        className="tray-item"
                        onClick={() => addPart(kind)}
                      >
                        <PartIcon kind={kind} size={24} />
                        <strong>{t(PARTS[kind].name)}</strong>
                        <small>{t(PARTS[kind].sub)}</small>
                      </button>
                    ))}
                </section>
              );
            })}
        </aside>
      )}

      <main className="canvas" onPointerDownCapture={drag.onPress}>
        <ReactFlow<HNode, Edge>
          nodes={nodes}
          edges={edges}
          nodeTypes={nodeTypes}
          edgeTypes={edgeTypes}
          onNodesChange={drag.onNodesChange}
          onEdgesChange={onEdgesChange}
          onNodeDragStart={drag.onNodeDragStart}
          onNodeDragStop={drag.onNodeDragStop}
          onConnect={onConnect}
          onConnectEnd={onConnectEnd}
          isValidConnection={isValidConnection}
          onBeforeDelete={async () => {
            drag.flush();
            beforeDelete.current = st().snap();
            return true;
          }}
          onDelete={() => {
            if (beforeDelete.current) st().commit(beforeDelete.current);
            beforeDelete.current = null;
          }}
          connectionLineComponent={CordLine}
          connectionRadius={tuning.reach}
          nodeDragThreshold={2}
          forceColorMode={theme}
          defaultViewport={{ x: 224, y: 44, zoom: 1 }}
          minZoom={0.4}
          maxZoom={1.6}
          deleteKeyCode={["Backspace", "Delete"]}
          onPaneContextMenu={(e) => menuAt(e, paneItems())}
          onNodeContextMenu={(e, node) => menuAt(e, nodeItems(node))}
          onSelectionContextMenu={(e, picked) =>
            menuAt(e, [
              {
                label: t("選んだものを削除"),
                hint: "⌫",
                keys: "Backspace",
                run: () => flow.deleteElements({ nodes: picked }),
              },
            ])
          }
          onEdgeContextMenu={(e, edge) =>
            menuAt(e, [
              {
                label: t("線を外す"),
                hint: "⌫",
                keys: "Backspace",
                run: () => flow.deleteElements({ edges: [edge] }),
              },
            ])
          }
        >
          <Background
            variant={BackgroundVariant.Dots}
            gap={24}
            size={1.5}
            color="var(--aurora-color-border-default)"
          />
          <InkLayer />
          <Retract />
        </ReactFlow>
        {pen && <PenPad flush={drag.flush} onMenu={(e) => menuAt(e, paneItems())} />}
        <ContextMenu />
        {toast && (
          <output key={toast.n} className="toast">
            {toast.text}
          </output>
        )}
      </main>

      <Pane />

      <Dock hidden={hidden.right} />
    </div>
  );
}
