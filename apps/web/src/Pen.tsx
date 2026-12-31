// ペン。持っているあいだはキャンバスの上に描く面をかぶせ、描いた線を離した瞬間に読む（stroke.ts）。
// つなぐ・箱にするは今までの操作と同じ決まり（canConnect・canNest）で確かめ、同じ音と動きで返す。
// 書きこみは図と一緒に保存するが、コードにも AI レビューにも渡さない。
// 消しゴムに持ちかえると（またはペン先の消しゴム側で）、なぞったところに触れた書きこみを消す。

import { type Edge, useReactFlow, ViewportPortal } from "@xyflow/react";
import { useEffect, useRef } from "react";
import { create } from "zustand";
import { absOf, type XY } from "./geometry";
import { t } from "./i18n";
import { canConnect, type PartKind } from "./parts";
import { knock } from "./sound";
import { type HNode, makeNode, ordered, type Snap, useStore } from "./store";
import {
  around,
  distanceTo,
  frame,
  lengthOf,
  pathOf,
  type Rect,
  readStroke,
  thin,
  wrapFor,
} from "./stroke";

const st = useStore.getState;
let serial = 0;

function freshId(prefix: string) {
  const taken = new Set([...st().nodes.map((n) => n.id), ...st().ink.map((k) => k.id)]);
  let id = `${prefix}-p${++serial}`;
  while (taken.has(id)) id = `${prefix}-p${++serial}`;
  return id;
}

/** 消しゴムの半径（画面の px）。拡大・縮小しても、指で触れる大きさは変えない。 */
const ERASER = 12;

/** a から b へ動いた消しゴムに触れた書きこみ。間を半径の半分ずつ区切って、速く動かしても飛ばさない。 */
function touched(a: XY, b: XY, r: number): Set<string> {
  const steps = Math.max(1, Math.ceil(Math.hypot(b.x - a.x, b.y - a.y) / (r / 2)));
  const hit = new Set<string>();
  for (const k of st().ink) {
    for (let i = 0; i <= steps; i++) {
      const p = { x: a.x + ((b.x - a.x) * i) / steps, y: a.y + ((b.y - a.y) * i) / steps };
      if (distanceTo(k.d, p) < r) {
        hit.add(k.id);
        break;
      }
    }
  }
  return hit;
}

// 消える途中の線。図には入れないので、store とは分けておく
const useFade = create<{ d: string; n: number } | null>(() => null);

/** 書きこみ。キャンバスと一緒に動く。消える途中の線（つないだ・箱にしたあと）もここに描く。 */
export function InkLayer() {
  const ink = useStore((s) => s.ink);
  const fade = useFade((s) => s);
  return (
    <ViewportPortal>
      <svg className="ink" aria-hidden="true">
        {ink.map((k) => (
          <path key={k.id} d={pathOf(k.d)} />
        ))}
        {fade && <path key={fade.n} className="fade" d={fade.d} />}
      </svg>
    </ViewportPortal>
  );
}

/** 線でつなぐ。描いた向きでつながらず、逆ならつながるときは、逆向きにつなぐ。 */
function connect(from: HNode, to: HNode) {
  const a = from.data.kind as PartKind;
  const b = to.data.kind as PartKind;
  const v = canConnect(a, b);
  const [s, d] = v.ok ? [from, to] : canConnect(b, a).ok ? [to, from] : [null, null];
  if (!s || !d) {
    if (!v.ok) {
      st().play([from.id], "shake");
      knock("reject");
      st().say(`${v.why} ${v.fix}`, "no");
    }
    return;
  }
  if (!st().edges.some((e) => e.source === s.id && e.target === d.id)) {
    const before = st().snap();
    st().setEdges((es) => [
      ...es,
      { id: `${s.id}>${d.id}`, source: s.id, target: d.id, type: "cord" } as Edge,
    ]);
    st().commit(before);
  }
  st().play([s.id, d.id], "pop");
  knock("snap");
}

/** 囲んだ部品を箱に入れる。入れられなければ false（線は書きこみとして残す）。 */
function enclose(ids: string[]): boolean {
  const nodes = st().nodes;
  const w = wrapFor(nodes, ids, t);
  if (!w.ok) {
    if (w.why) st().say(`${t("書きこみとして残しました。")} ${w.why} ${w.fix}`.trim(), "info");
    return false;
  }
  const before = st().snap();
  const inner = w.make.at(-1) as "vpc" | "subnet";
  // 内側の箱から外へ、大きさを決める
  const rects: Rect[] = [frame(nodes, ids, inner)];
  for (let i = w.make.length - 2; i >= 0; i--) rects.unshift(around([rects[0]], w.make[i]));
  let next = nodes;
  let parent = w.parent;
  const made: string[] = [];
  w.make.forEach((kind, i) => {
    const r = rects[i];
    const base = absOf(next, parent);
    let x = r.x - base.x;
    let y = r.y - base.y;
    if (parent) {
      // 今ある箱の中に作るときは、その箱の余白の内側に置き、足りなければ箱を広げる
      x = Math.max(12, x);
      y = Math.max(40, y);
      const pid = parent;
      next = next.map((n) =>
        n.id === pid
          ? {
              ...n,
              width: Math.max(n.width ?? 0, x + r.w + 12),
              height: Math.max(n.height ?? 0, y + r.h + 12),
            }
          : n,
      );
    }
    const box = makeNode(kind, freshId(kind), Math.round(x), Math.round(y), parent);
    box.width = r.w;
    box.height = r.h;
    next = [...next, box];
    made.push(box.id);
    parent = box.id;
  });
  const home = absOf(next, parent);
  const moved = new Set(ids);
  next = next.map((n) => {
    if (!moved.has(n.id)) return n;
    const a = absOf(next, n.id);
    return { ...n, parentId: parent, position: { x: a.x - home.x, y: a.y - home.y } };
  });
  useStore.setState({ nodes: ordered(next) });
  st().commit(before);
  st().play(made, "drop");
  knock("snap");
  return true;
}

/** ペンを持っているあいだ、キャンバスにかぶせる描く面。 */
export function PenPad({
  flush,
  onMenu,
}: {
  flush: () => void;
  /** 描く面の上で右クリックしたとき（下のキャンバスには届かないので、ここで受ける）。 */
  onMenu: (e: MouseEvent) => void;
}) {
  const flow = useReactFlow<HNode, Edge>();
  const eraser = useStore((s) => s.eraser);
  const pad = useRef<HTMLDivElement>(null);
  const live = useRef<SVGPathElement>(null);
  const ring = useRef<SVGCircleElement>(null);
  // 消しゴムでなぞっている途中。消すのはその場で、元に戻すは離したときに 1 回にまとめる
  const rub = useRef<{ id: number; last: XY; before: Snap; count: number } | null>(null);
  const stroke = useRef<{
    id: number;
    pts: XY[];
    screen: number[];
    left: number;
    top: number;
  } | null>(null);

  // 右クリック。メニューの項目は開くたびに App が作るので、最新の関数を呼ぶ
  const menu = useRef(onMenu);
  menu.current = onMenu;
  useEffect(() => {
    const el = pad.current;
    if (!el) return;
    const open = (e: MouseEvent) => menu.current(e);
    el.addEventListener("contextmenu", open);
    return () => el.removeEventListener("contextmenu", open);
  }, []);

  // ペンに持ちかえたら、消しゴムの輪をしまう
  useEffect(() => {
    if (!eraser) ring.current?.style.setProperty("visibility", "hidden");
  }, [eraser]);

  // ホイールとトラックパッドのつまみで、指した場所を中心に拡大・縮小する（React Flow と同じ向き）
  useEffect(() => {
    const el = pad.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const r = el.getBoundingClientRect();
      const { x, y, zoom } = flow.getViewport();
      const k = Math.min(
        1.6,
        Math.max(0.4, zoom * Math.exp(-e.deltaY * (e.ctrlKey ? 0.01 : 0.002))),
      );
      const px = e.clientX - r.left;
      const py = e.clientY - r.top;
      flow.setViewport({ x: px - ((px - x) * k) / zoom, y: py - ((py - y) * k) / zoom, zoom: k });
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [flow]);

  // 消しゴムの輪を、指しているところに出す
  const showRing = (e: React.PointerEvent | null) => {
    const el = ring.current;
    const r = pad.current?.getBoundingClientRect();
    if (!el || !r) return;
    const on = e && (st().eraser || rub.current);
    el.style.visibility = on ? "visible" : "hidden";
    if (on) {
      el.setAttribute("cx", String(e.clientX - r.left));
      el.setAttribute("cy", String(e.clientY - r.top));
    }
  };

  const rubTo = (p: XY) => {
    const r = rub.current;
    if (!r) return;
    const gone = touched(r.last, p, ERASER / flow.getZoom());
    r.last = p;
    if (!gone.size) return;
    r.count += gone.size;
    useStore.setState((x) => ({ ink: x.ink.filter((k) => !gone.has(k.id)) }));
  };

  const rubEnd = () => {
    const r = rub.current;
    if (!r) return;
    rub.current = null;
    st().commit(r.before);
    if (r.count) knock("place");
  };

  const down = (e: React.PointerEvent) => {
    // ペン先の消しゴム側（button 5）は、消しゴムに持ちかえていなくても消しゴムとして使う
    const rubbing = st().eraser || e.button === 5;
    if ((e.button !== 0 && !rubbing) || stroke.current || rub.current) return;
    e.preventDefault();
    flush();
    pad.current?.setPointerCapture(e.pointerId);
    if (rubbing) {
      const p = flow.screenToFlowPosition({ x: e.clientX, y: e.clientY });
      rub.current = { id: e.pointerId, last: p, before: st().snap(), count: 0 };
      showRing(e);
      rubTo(p);
      return;
    }
    const r = pad.current?.getBoundingClientRect();
    const left = r?.left ?? 0;
    const top = r?.top ?? 0;
    stroke.current = {
      id: e.pointerId,
      pts: [flow.screenToFlowPosition({ x: e.clientX, y: e.clientY })],
      screen: [e.clientX - left, e.clientY - top],
      left,
      top,
    };
    // 描いている線も、残る書きこみと同じ太さに見せる
    live.current?.setAttribute("d", "");
    live.current?.style.setProperty("stroke-width", String(2.5 * flow.getZoom()));
  };

  const move = (e: React.PointerEvent) => {
    showRing(e);
    // 速く描いたときに間の点を落とさないよう、まとめて届いた点も拾う
    const events = e.nativeEvent.getCoalescedEvents?.() ?? [e.nativeEvent];
    if (rub.current?.id === e.pointerId) {
      for (const ev of events.length ? events : [e.nativeEvent]) {
        rubTo(flow.screenToFlowPosition({ x: ev.clientX, y: ev.clientY }));
      }
      return;
    }
    const s = stroke.current;
    if (!s || s.id !== e.pointerId) return;
    for (const ev of events.length ? events : [e.nativeEvent]) {
      s.pts.push(flow.screenToFlowPosition({ x: ev.clientX, y: ev.clientY }));
      s.screen.push(ev.clientX - s.left, ev.clientY - s.top);
    }
    live.current?.setAttribute("d", pathOf(s.screen));
  };

  const up = (e: React.PointerEvent) => {
    if (rub.current?.id === e.pointerId) {
      rubEnd();
      if (e.pointerType !== "mouse") showRing(null);
      return;
    }
    const s = stroke.current;
    if (!s || s.id !== e.pointerId) return;
    stroke.current = null;
    live.current?.setAttribute("d", "");
    const zoom = flow.getZoom();
    const pts = thin(s.pts);
    // ほとんど動かさずに離した → 押したところの書きこみを消す
    if (lengthOf(pts) * zoom < 4) {
      const p = s.pts[0];
      const hit = st()
        .ink.map((k) => ({ k, gap: distanceTo(k.d, p) }))
        .filter((x) => x.gap * zoom < 10)
        .sort((a, b) => a.gap - b.gap)[0];
      if (hit) {
        const before = st().snap();
        useStore.setState((x) => ({ ink: x.ink.filter((k) => k.id !== hit.k.id) }));
        st().commit(before);
        knock("place");
      }
      return;
    }
    const d = pts.flatMap((p) => [Math.round(p.x * 10) / 10, Math.round(p.y * 10) / 10]);
    const reading = readStroke(pts, st().nodes);
    const fade = () => useFade.setState((f) => ({ d: pathOf(d), n: (f?.n ?? 0) + 1 }), true);
    if (reading.kind === "connect") {
      const nodes = st().nodes;
      const a = nodes.find((n) => n.id === reading.from);
      const b = nodes.find((n) => n.id === reading.to);
      if (a && b) connect(a, b);
      fade();
      return;
    }
    if (reading.kind === "enclose" && enclose(reading.ids)) {
      fade();
      return;
    }
    const before = st().snap();
    useStore.setState((x) => ({ ink: [...x.ink, { id: freshId("ink"), d }] }));
    st().commit(before);
  };

  const cancel = () => {
    stroke.current = null;
    live.current?.setAttribute("d", "");
    // 途中まで消した分は、元に戻せるように残す
    rubEnd();
    showRing(null);
  };

  return (
    <div
      ref={pad}
      className={eraser ? "pen-pad erase" : "pen-pad"}
      onPointerDown={down}
      onPointerMove={move}
      onPointerUp={up}
      onPointerCancel={cancel}
      onPointerLeave={() => rub.current || showRing(null)}
    >
      <svg aria-hidden="true">
        <path ref={live} className="pen-live" />
        <circle ref={ring} className="eraser-ring" r={ERASER} style={{ visibility: "hidden" }} />
      </svg>
    </div>
  );
}
