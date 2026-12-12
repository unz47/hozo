// 部品をつかんで動かす側の手ざわり：箱に落とすと入る、入らない箱からは弾かれて元に戻る。
//
// React Flow は「手の位置どおりの座標」（raw）を毎回くれる。
// 離したあとは、raw を行き先に置きかえ、ずれ（o）をばねで 0 に寄せて落ち着かせる。

import type { OnNodeDrag, OnNodesChange } from "@xyflow/react";
import { useCallback, useEffect, useRef } from "react";
import { absOf, add, len, sizeOf, sub, type XY } from "./geometry";
import { canNest, type PartKind, type Verdict } from "./parts";
import { knock } from "./sound";
import { type HNode, ordered, type Snap, useStore } from "./store";
import { finishTidy } from "./tidy";
import { tuning } from "./tuning";

interface Session {
  id: string;
  kind: PartKind;
  before: Snap;
  startPos: XY;
  raw: XY;
  o: XY;
  v: XY;
  phase: "drag" | "settle";
}

const st = () => useStore.getState();

/** その点を含む、いちばん内側の箱。 */
function boxAt(nodes: HNode[], point: XY, selfId: string): HNode | null {
  let best: HNode | null = null;
  for (const n of nodes) {
    if (n.type !== "box" || n.id === selfId || n.parentId === selfId) continue;
    const p = absOf(nodes, n.id);
    const { w, h } = sizeOf(n);
    if (point.x < p.x || point.x > p.x + w || point.y < p.y || point.y > p.y + h) continue;
    if (!best || (n.zIndex ?? 0) > (best.zIndex ?? 0)) best = n;
  }
  return best;
}

/** 箱の中での置き場所：刻みに合わせ、はみ出さないようにする。 */
function slotIn(box: HNode, child: HNode, rel: XY): XY {
  const b = sizeOf(box);
  const c = sizeOf(child);
  const g = tuning.grid;
  const pad = 16;
  const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));
  return {
    x: clamp(Math.round(rel.x / g) * g, pad, Math.max(pad, b.w - c.w - pad)),
    y: clamp(Math.round(rel.y / g) * g, 44, Math.max(44, b.h - c.h - pad)),
  };
}

export function useDrag() {
  const session = useRef<Session | null>(null);
  const raf = useRef(0);
  const lastT = useRef(0);
  const multiBefore = useRef<Snap | null>(null);
  const pressed = useRef<Snap | null>(null);

  const write = useCallback((s: Session) => {
    const pos = add(s.raw, s.o);
    st().setNodes((ns) => ns.map((n) => (n.id === s.id ? { ...n, position: pos } : n)));
  }, []);

  /** 動いている途中の部品を、行き先にすぐ置いて終わらせる（undo や次の操作の前に呼ぶ）。 */
  const flush = useCallback(() => {
    finishTidy();
    const s = session.current;
    if (!s) return;
    cancelAnimationFrame(raf.current);
    s.o = { x: 0, y: 0 };
    write(s);
    session.current = null;
    if (st().hotBox) useStore.setState({ hotBox: null });
  }, [write]);

  /** 押した瞬間に呼ぶ。React Flow は開始の通知より先に数 px 動かすことがあるので、控えはここで取る。 */
  const onPress = useCallback(() => {
    flush();
    pressed.current = st().snap();
  }, [flush]);

  const tick = useCallback(
    (t: number) => {
      const s = session.current;
      if (s?.phase !== "settle") return;
      const dt = Math.min((t - lastT.current) / 1000 || 1 / 60, 1 / 30);
      lastT.current = t;
      const k = tuning.settle;
      const c = 2 * Math.sqrt(k);
      s.v.x += (-k * s.o.x - c * s.v.x) * dt;
      s.v.y += (-k * s.o.y - c * s.v.y) * dt;
      s.o.x += s.v.x * dt;
      s.o.y += s.v.y * dt;
      if (len(s.o) < 0.3 && len(s.v) < 8) {
        s.o = { x: 0, y: 0 };
        write(s);
        session.current = null;
        return;
      }
      write(s);
      raf.current = requestAnimationFrame(tick);
    },
    [write],
  );

  /** いま上にいる箱を光らせる（入るなら藍、入らないなら斜線）。 */
  const hint = useCallback((s: Session) => {
    let hot: { id: string; ok: boolean } | null = null;
    if (s.kind !== "vpc") {
      const nodes = st().nodes;
      const me = nodes.find((n) => n.id === s.id);
      if (me) {
        const { w, h } = sizeOf(me);
        const center = add(add(absOf(nodes, me.parentId), s.raw), { x: w / 2, y: h / 2 });
        const box = boxAt(nodes, center, s.id);
        if (box) hot = { id: box.id, ok: canNest(s.kind, box.data.kind).ok };
      }
    }
    const cur = st().hotBox;
    if (cur?.id !== hot?.id || cur?.ok !== hot?.ok) useStore.setState({ hotBox: hot });
  }, []);

  const onNodesChange: OnNodesChange<HNode> = useCallback(
    (changes) => {
      const s = session.current;
      if (s) {
        for (const c of changes.getForNode(s.id)) {
          if (c.type !== "position" || !c.position) continue;
          if (s.phase === "drag" && c.dragging) s.raw = { ...c.position };
          c.position = add(s.raw, s.o);
        }
        if (s.phase === "drag") hint(s);
      }
      st().setNodes((ns) => changes.applyTo(ns));
    },
    [hint],
  );

  const onNodeDragStart: OnNodeDrag<HNode> = useCallback((_e, node, nodes) => {
    const before = pressed.current ?? st().snap();
    if (nodes.length !== 1) {
      multiBefore.current = before;
      return;
    }
    const rest = before.nodes.find((n) => n.id === node.id)?.position ?? node.position;
    session.current = {
      id: node.id,
      kind: node.data.kind,
      before,
      startPos: { ...rest },
      raw: { ...node.position },
      o: { x: 0, y: 0 },
      v: { x: 0, y: 0 },
      phase: "drag",
    };
  }, []);

  const onNodeDragStop: OnNodeDrag<HNode> = useCallback(() => {
    const s = session.current;
    if (!s) {
      if (multiBefore.current) st().commit(multiBefore.current);
      multiBefore.current = null;
      return;
    }
    const nodes = st().nodes;
    const me = nodes.find((n) => n.id === s.id);
    if (!me) {
      session.current = null;
      return;
    }
    const parentAbs = absOf(nodes, me.parentId);
    const shownAbs = add(parentAbs, s.raw);
    const { w, h } = sizeOf(me);

    /** 行き先を決めて、そこへばねで落ち着かせる。親の箱が変わるならここで付け替える。 */
    const settleTo = (targetAbs: XY, parentId: string | undefined) => {
      const newParentAbs = absOf(nodes, parentId);
      const target = sub(targetAbs, newParentAbs);
      s.o = sub(sub(shownAbs, newParentAbs), target);
      s.raw = target;
      s.phase = "settle";
      st().setNodes((ns) =>
        ordered(ns.map((n) => (n.id === s.id ? { ...n, parentId, position: add(s.raw, s.o) } : n))),
      );
    };
    const bounceBack = (v: Extract<Verdict, { ok: false }>) => {
      settleTo(add(parentAbs, s.startPos), me.parentId);
      st().play([s.id], "shake");
      knock("reject");
      st().say(`${v.why} ${v.fix}`, "no");
    };

    const box = s.kind === "vpc" ? null : boxAt(nodes, add(shownAbs, { x: w / 2, y: h / 2 }), s.id);
    if (!box) {
      settleTo(shownAbs, undefined);
    } else {
      const v = canNest(s.kind, box.data.kind);
      if (!v.ok) {
        bounceBack(v);
      } else {
        const boxAbs = absOf(nodes, box.id);
        settleTo(add(boxAbs, slotIn(box, me, sub(shownAbs, boxAbs))), box.id);
        if (me.parentId !== box.id) {
          st().play([s.id], "drop");
          knock("nest");
        }
      }
    }
    if (st().hotBox) useStore.setState({ hotBox: null });

    // undo で戻る先は「つかむ前」。行き先はもう決まっているので、ここで控えを積む
    const landed = st().snap();
    for (const n of landed.nodes) if (n.id === s.id) n.position = { ...s.raw };
    if (JSON.stringify(landed) !== JSON.stringify(s.before)) {
      useStore.setState((state) => ({ past: [...state.past, s.before], future: [] }));
    }
    lastT.current = performance.now();
    raf.current = requestAnimationFrame(tick);
  }, [tick]);

  useEffect(() => () => cancelAnimationFrame(raf.current), []);

  return { onNodesChange, onNodeDragStart, onNodeDragStop, onPress, flush };
}
