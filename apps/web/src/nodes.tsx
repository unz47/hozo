import {
  BaseEdge,
  type ConnectionLineComponentProps,
  type EdgeProps,
  getBezierPath,
  Handle,
  type NodeProps,
  NodeResizeControl,
  Position,
  ResizeControlVariant,
  useConnection,
  ViewportPortal,
} from "@xyflow/react";
import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { levelOf, useFindings } from "./engine";
import { type Limit, resizeLimits } from "./geometry";
import { useT } from "./i18n";
import { PartIcon } from "./icons";
import {
  canConnect,
  hasHole,
  hasPeg,
  MIN_BOX,
  NOTE,
  OUTSIDE,
  PARTS,
  type PartKind,
  PIECE,
  pieceHeight,
  shownProps,
  titleOf,
} from "./parts";
import { type FxKind, type HNode, type Snap, useStore } from "./store";
import { tuning } from "./tuning";

const FRAMES: Record<FxKind, { keyframes: Keyframe[]; duration: number }> = {
  // はまった瞬間にだけ、小さく弾む
  pop: {
    keyframes: [
      { scale: "1" },
      { scale: "1.07", offset: 0.28 },
      { scale: "0.985", offset: 0.62 },
      { scale: "1" },
    ],
    duration: 230,
  },
  // 弾かれて揺れる
  shake: {
    keyframes: [
      { translate: "0 0" },
      { translate: "-7px 0", offset: 0.15 },
      { translate: "6px 0", offset: 0.35 },
      { translate: "-4px 0", offset: 0.55 },
      { translate: "2px 0", offset: 0.78 },
      { translate: "0 0" },
    ],
    duration: 340,
  },
  // 箱の中に落ちる
  drop: {
    keyframes: [{ scale: "1.05" }, { scale: "0.98", offset: 0.6 }, { scale: "1" }],
    duration: 200,
  },
};

const calm = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

/** 演出の番号が変わるたびに、1 回だけ再生する。 */
function useFx(id: string) {
  const ref = useRef<HTMLDivElement>(null);
  const fx = useStore((s) => s.fx[id]);
  const played = useRef(0);
  useEffect(() => {
    if (!fx || fx.n === played.current || !ref.current) return;
    played.current = fx.n;
    if (calm()) return;
    const f = FRAMES[fx.kind];
    ref.current.animate(f.keyframes, { duration: f.duration, easing: "ease-out" });
  }, [fx]);
  return ref;
}

export const PieceNode = memo(function PieceNode({ id, data, height, selected }: NodeProps<HNode>) {
  // つまみは、触れているか選んでいる部品にだけ付ける（部品が多いときに軽くするため）。線を引いている間は付けない
  const [over, setOver] = useState(false);
  const t = useT();
  const part = PARTS[data.kind];
  const label = titleOf(data);
  const shown = shownProps(data);
  const floor = pieceHeight(shown.length);
  // 広げたぶんだけ、アイコンも大きくする
  const icon = Math.round(Math.min(96, 36 + Math.max(0, (height ?? floor) - floor) * 0.6));
  const ref = useFx(id);
  const glowing = useStore((s) => s.glow.includes(id));
  const risk = useFindings((s) => levelOf(s.list, id));
  // 線を引いている間、自分の穴（または栓）にはまるかどうかを見せる
  const pulling = useConnection<HNode, string>((c) =>
    c.inProgress ? `${c.fromNode.id}|${c.fromNode.data.kind}|${c.fromHandle.type}` : "",
  );
  let hole = "";
  let peg = "";
  if (pulling) {
    const [fromId, fromKind, fromType] = pulling.split("|") as [string, PartKind, string];
    if (fromId !== id) {
      if (fromType === "source") hole = canConnect(fromKind, data.kind).ok ? "can" : "cannot";
      else peg = canConnect(data.kind, fromKind).ok ? "can" : "cannot";
    }
  }
  return (
    <div
      className="piece-wrap"
      onPointerEnter={() => !pulling && setOver(true)}
      onPointerLeave={() => setOver(false)}
    >
      {(over || selected) && !pulling && (
        <Resizers id={id} floor={{ w: PIECE.minW, h: floor }} cornersOnly />
      )}
      <div
        ref={ref}
        className={`piece ${OUTSIDE.includes(data.kind) ? "outside" : ""} ${glowing ? "glow" : ""} ${risk}`}
        data-kind={data.kind}
      >
        {risk && (
          <span
            className={`risk-mark ${risk}`}
            role="img"
            aria-label={t(risk === "danger" ? "危険" : "注意")}
          >
            !
          </span>
        )}
        <div className="piece-head">
          <PartIcon kind={data.kind} size={icon} />
          <span className="piece-text">
            <strong>{label.title}</strong>
            <small>{label.sub}</small>
          </span>
        </div>
        {shown.length > 0 && (
          <dl className="piece-props">
            {shown.map((p) => (
              <div key={p.key}>
                <dt>{p.label}</dt>
                <dd>{p.text}</dd>
              </div>
            ))}
          </dl>
        )}
        {hasHole(data.kind) && (
          <Handle
            type="target"
            position={Position.Left}
            className={`port hole ${hole}`}
            aria-label={t("{name} の穴", { name: t(part.name) })}
          />
        )}
        {hasPeg(data.kind) && (
          <Handle
            type="source"
            position={Position.Right}
            className={`port peg ${peg}`}
            aria-label={t("{name} の栓", { name: t(part.name) })}
          />
        )}
      </div>
    </div>
  );
});

/** 大きさを変える前の控え（undo で戻る先）。 */
let beforeResize: Snap | null = null;

const SIDES = ["left", "right", "top", "bottom"] as const;
const CORNERS = [
  ["top-left", "left", "top"],
  ["top-right", "right", "top"],
  ["bottom-left", "left", "bottom"],
  ["bottom-right", "right", "bottom"],
] as const;
const across = (l: Limit) => ({ minWidth: l.min, maxWidth: l.max });
const down = (l: Limit) => ({ minHeight: l.min, maxHeight: l.max });

/** 辺と角をつかんで大きさを変えるための、8 つのつかみどころ。 */
function Resizers({
  id,
  floor,
  cornersOnly,
}: {
  id: string;
  floor: { w: number; h: number };
  /** 部品は左右の辺に穴と栓があるので、角だけをつかませる */
  cornersOnly?: boolean;
}) {
  // 辺ごとの大きさの限界。値が変わったときだけ描き直すよう、文字列にして受け取る
  const limits = useStore((s) => JSON.stringify(resizeLimits(s.nodes, id, floor)));
  const sides = cornersOnly ? [] : SIDES;
  const lim = JSON.parse(limits) as ReturnType<typeof resizeLimits>;
  const undoable = {
    onResizeStart: () => {
      beforeResize = useStore.getState().snap();
    },
    onResizeEnd: () => {
      if (beforeResize) useStore.getState().commit(beforeResize);
      beforeResize = null;
    },
  };
  return (
    <>
      {sides.map((side) => (
        <NodeResizeControl
          key={side}
          position={side}
          variant={ResizeControlVariant.Line}
          className="box-edge"
          {...(side === "left" || side === "right" ? across(lim[side]) : down(lim[side]))}
          {...undoable}
        />
      ))}
      {CORNERS.map(([corner, x, y]) => (
        <NodeResizeControl
          key={corner}
          position={corner}
          className="box-grip"
          {...across(lim[x])}
          {...down(lim[y])}
          {...undoable}
        />
      ))}
    </>
  );
}

const NOTE_FLOOR = { w: NOTE.minW, h: NOTE.minH };

/** 自由に書けるメモ。上の帯をつかんで動かし、下に文字を書く。 */
export const NoteNode = memo(function NoteNode({ id, data }: NodeProps<HNode>) {
  const ref = useFx(id);
  const t = useT();
  // 文字の入力は、欄に入ってから出るまでを undo の 1 手にする
  const typing = useRef<Snap | null>(null);
  return (
    <>
      <Resizers id={id} floor={NOTE_FLOOR} />
      <div ref={ref} className="note">
        <span className="note-grip" />
        <textarea
          className="nodrag nowheel nopan"
          value={String(data.props.text ?? "")}
          placeholder={t("メモ")}
          aria-label={t("メモ")}
          spellCheck={false}
          onFocus={() => {
            typing.current = useStore.getState().snap();
          }}
          onChange={(e) => {
            const text = e.target.value;
            useStore
              .getState()
              .setNodes((ns) =>
                ns.map((n) =>
                  n.id === id ? { ...n, data: { ...n.data, props: { ...n.data.props, text } } } : n,
                ),
              );
          }}
          onBlur={() => {
            if (typing.current) useStore.getState().commit(typing.current);
            typing.current = null;
          }}
        />
      </div>
    </>
  );
});

export const BoxNode = memo(function BoxNode({ id, data }: NodeProps<HNode>) {
  const t = useT();
  const label = titleOf(data);
  const ref = useFx(id);
  const hot = useStore((s) => (s.hotBox?.id === id ? s.hotBox : null));
  const glowing = useStore((s) => s.glow.includes(id));
  const risk = useFindings((s) => levelOf(s.list, id));
  return (
    <>
      <Resizers id={id} floor={MIN_BOX[data.kind as "vpc" | "subnet"]} />
      <div
        ref={ref}
        className={`box ${hot ? (hot.ok ? "hot" : "shut") : ""} ${glowing ? "glow" : ""} ${risk}`}
        data-kind={data.kind}
      >
        {risk && (
          <span
            className={`risk-mark ${risk}`}
            role="img"
            aria-label={t(risk === "danger" ? "危険" : "注意")}
          >
            !
          </span>
        )}
        <span className="box-label">
          <PartIcon kind={data.kind} size={18} data={data} />
          <strong>{label.title}</strong>
          <small>{label.sub}</small>
          {shownProps(data).map((p) => (
            <small key={p.key} className="box-prop">
              {p.text}
            </small>
          ))}
        </span>
      </div>
    </>
  );
});

/** つながった線。 */
export const CordEdge = memo(function CordEdge(props: EdgeProps) {
  const [path] = getBezierPath(props);
  const glowing = useStore((s) => s.glow.includes(props.id));
  return (
    <>
      <BaseEdge path={path} className="cord-under" interactionWidth={18} />
      <BaseEdge
        path={path}
        className={`cord ${props.selected || glowing ? "selected" : ""}`}
        interactionWidth={0}
      />
    </>
  );
});

/**
 * 引き出している途中の線。操作感の核。
 *
 * React Flow は、線の先が穴の近くに来ると行き先（to）を穴の位置に切り替える。
 * そのまま描くと瞬間移動になるので、切り替わった瞬間の「見えていた位置との差」（o）を覚えて、
 * ばねで 0 に寄せる。これで、磁石に吸われるように穴へ滑りこむ。
 */
export function CordLine(props: ConnectionLineComponentProps<HNode>) {
  const { fromX, fromY, toX, toY, fromPosition, toPosition, connectionStatus } = props;
  const under = useRef<SVGPathElement>(null);
  const over = useRef<SVGPathElement>(null);
  const tip = useRef<SVGCircleElement>(null);
  const sim = useRef({
    props,
    shown: { x: toX, y: toY },
    o: { x: 0, y: 0 },
    v: { x: 0, y: 0 },
    status: connectionStatus,
    raf: 0,
    last: 0,
  });

  const draw = () => {
    const s = sim.current;
    const p = s.props;
    s.shown = { x: p.toX + s.o.x, y: p.toY + s.o.y };
    const [d] = getBezierPath({
      sourceX: p.fromX,
      sourceY: p.fromY,
      sourcePosition: p.fromPosition,
      targetX: s.shown.x,
      targetY: s.shown.y,
      targetPosition: p.toPosition,
    });
    under.current?.setAttribute("d", d);
    over.current?.setAttribute("d", d);
    tip.current?.setAttribute("cx", String(s.shown.x));
    tip.current?.setAttribute("cy", String(s.shown.y));
  };

  const step = (t: number) => {
    const s = sim.current;
    // 最初のフレームの時刻は、始めた時刻より前のことがある。そのときは 1 フレーム分とみなす
    const raw = (t - s.last) / 1000;
    const dt = raw > 0 ? Math.min(raw, 1 / 30) : 1 / 60;
    s.last = t;
    // はまらない穴の近くでは、線の先を少し押し返す
    let gx = 0;
    let gy = 0;
    const p = s.props;
    if (p.connectionStatus === "invalid" && p.toNode && p.toHandle) {
      // toHandle の x, y は、React Flow がもう穴の中心の絶対座標にしてある
      const hx = p.toHandle.x;
      const hy = p.toHandle.y;
      const dx = p.toX - hx;
      const dy = p.toY - hy;
      const d = Math.hypot(dx, dy) || 1;
      const push = tuning.repel * Math.max(0, 1 - d / tuning.reach);
      gx = (dx / d) * push;
      gy = (dy / d) * push;
    }
    const k = tuning.stiffness;
    const c = 2 * tuning.damping * Math.sqrt(k);
    s.v.x += (-k * (s.o.x - gx) - c * s.v.x) * dt;
    s.v.y += (-k * (s.o.y - gy) - c * s.v.y) * dt;
    s.o.x += s.v.x * dt;
    s.o.y += s.v.y * dt;
    const still = Math.hypot(s.o.x - gx, s.o.y - gy) < 0.2 && Math.hypot(s.v.x, s.v.y) < 6;
    if (still) {
      s.o = { x: gx, y: gy };
      s.raf = 0;
    } else {
      s.raf = requestAnimationFrame(step);
    }
    draw();
  };

  useLayoutEffect(() => {
    const s = sim.current;
    // 行き先が穴に切り替わった（または穴から外れた）瞬間：見えていた位置から続ける
    if (s.status !== connectionStatus && !calm()) {
      s.o = { x: s.shown.x - toX, y: s.shown.y - toY };
    }
    s.status = connectionStatus;
    s.props = props;
    draw();
    const moving = Math.hypot(s.o.x, s.o.y) > 0.2 || connectionStatus === "invalid";
    if (moving && !s.raf) {
      s.last = performance.now();
      s.raf = requestAnimationFrame(step);
    }
  });
  useEffect(() => () => cancelAnimationFrame(sim.current.raf), []);

  const [d] = getBezierPath({
    sourceX: fromX,
    sourceY: fromY,
    sourcePosition: fromPosition,
    targetX: sim.current.shown.x,
    targetY: sim.current.shown.y,
    targetPosition: toPosition,
  });
  return (
    <g className={`cord-line ${connectionStatus ?? ""}`}>
      <path ref={under} className="cord-under" d={d} fill="none" />
      <path ref={over} className="cord" d={d} fill="none" />
      <circle
        ref={tip}
        className="cord-tip"
        cx={sim.current.shown.x}
        cy={sim.current.shown.y}
        r={5}
      />
    </g>
  );
}

/** はまらなかった線が、手元へ巻き戻る。弾かれたときは揺れながら戻る。 */
export function Retract() {
  const job = useStore((s) => s.retract);
  const under = useRef<SVGPathElement>(null);
  const over = useRef<SVGPathElement>(null);
  const tip = useRef<SVGCircleElement>(null);
  const group = useRef<SVGGElement>(null);

  useEffect(() => {
    if (!job || calm()) return;
    const { from, to, shake } = job;
    const length = Math.hypot(to.x - from.x, to.y - from.y);
    const duration = Math.min(320, 140 + length * 0.5);
    // 線に直角な向き（揺れる向き）
    const nx = -(to.y - from.y) / (length || 1);
    const ny = (to.x - from.x) / (length || 1);
    const t0 = performance.now();
    let raf = 0;
    const frame = (t: number) => {
      const u = Math.min(1, (t - t0) / duration);
      const left = (1 - u) ** 2;
      const wag = shake ? Math.sin(u * Math.PI * 5) * 9 * (1 - u) : 0;
      const x = from.x + (to.x - from.x) * left + nx * wag;
      const y = from.y + (to.y - from.y) * left + ny * wag;
      const [d] = getBezierPath({
        sourceX: from.x,
        sourceY: from.y,
        sourcePosition: Position.Right,
        targetX: x,
        targetY: y,
        targetPosition: Position.Left,
      });
      under.current?.setAttribute("d", d);
      over.current?.setAttribute("d", d);
      tip.current?.setAttribute("cx", String(x));
      tip.current?.setAttribute("cy", String(y));
      if (group.current) group.current.style.opacity = String(u < 1 ? 1 : 0);
      if (u < 1) raf = requestAnimationFrame(frame);
    };
    raf = requestAnimationFrame(frame);
    return () => cancelAnimationFrame(raf);
  }, [job]);

  return (
    <ViewportPortal>
      <svg className="retract" aria-hidden="true">
        <g ref={group} className="cord-line invalid" style={{ opacity: 0 }}>
          <path ref={under} className="cord-under" fill="none" />
          <path ref={over} className="cord" fill="none" />
          <circle ref={tip} className="cord-tip" r={5} />
        </g>
      </svg>
    </ViewportPortal>
  );
}
