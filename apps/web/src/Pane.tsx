// 選んだ部品・線の詳細カード。見出しをつかんで好きな場所へ動かせて、右下の角で大きさを変えられる。
// 場所と大きさは覚えておく。

import { useEffect, useRef, useState } from "react";
import { Inspector } from "./Inspector";
import { useT } from "./i18n";

interface XY {
  x: number;
  y: number;
}
interface Size {
  w: number;
  h: number;
}

const POS_KEY = "pane-pos";
const SIZE_KEY = "pane-size";
const WIDTH = 272;
const MIN = { w: 240, h: 120 };
const EDGE = 8;
/** 上の帯の下から置ける。 */
const TOP = 72;

function load<T>(key: string, ok: (v: Record<string, unknown>) => boolean): T | null {
  try {
    const v = JSON.parse(localStorage.getItem(key) ?? "null");
    return v && typeof v === "object" && ok(v) ? (v as T) : null;
  } catch {
    return null;
  }
}
function save(key: string, value: unknown) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // 保存できなくても、動かすことはできる
  }
}
const finite = (...xs: unknown[]) => xs.every((x) => Number.isFinite(x));

/** 窓の中に収める（窓を小さくしたあとも、見出しと角はつかめる）。 */
const fitSize = (s: Size): Size => ({
  w: Math.min(Math.max(MIN.w, s.w), window.innerWidth - 2 * EDGE),
  h: Math.min(Math.max(MIN.h, s.h), window.innerHeight - TOP - EDGE),
});
const fitPos = (p: XY, w: number): XY => ({
  x: Math.min(Math.max(EDGE, p.x), Math.max(EDGE, window.innerWidth - w - EDGE)),
  y: Math.min(Math.max(TOP, p.y), Math.max(TOP, window.innerHeight - 48)),
});

/** 押してから離すまで、動きを受け取る。離したときに end を呼ぶ。 */
function follow(move: (m: PointerEvent) => void, end: () => void) {
  const up = () => {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    end();
  };
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
}

export function Pane() {
  const t = useT();
  const [pos, setPos] = useState<XY | null>(() => load<XY>(POS_KEY, (v) => finite(v.x, v.y)));
  const [size, setSize] = useState<Size | null>(() =>
    load<Size>(SIZE_KEY, (v) => finite(v.w, v.h)),
  );
  const [, redraw] = useState(0);
  const el = useRef<HTMLElement>(null);

  useEffect(() => {
    const onResize = () => redraw((n) => n + 1);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  // 見出しをつかんで動かす。入力欄の操作はそのまま通す
  const press = (e: React.PointerEvent) => {
    if (e.button !== 0 || !(e.target as HTMLElement).closest("h2") || !el.current) return;
    const box = el.current.getBoundingClientRect();
    const grab = { x: e.clientX - box.left, y: e.clientY - box.top };
    let last: XY | null = null;
    follow(
      (m) => {
        last = fitPos({ x: m.clientX - grab.x, y: m.clientY - grab.y }, box.width);
        setPos(last);
      },
      () => last && save(POS_KEY, last),
    );
    e.preventDefault();
  };

  // 右下の角をつかんで大きさを変える。動かしていなければ、いまの場所に固定してから広げる
  const grip = (e: React.PointerEvent) => {
    if (e.button !== 0 || !el.current) return;
    e.stopPropagation();
    e.preventDefault();
    const box = el.current.getBoundingClientRect();
    if (!pos) {
      const here = { x: box.left, y: box.top };
      setPos(here);
      save(POS_KEY, here);
    }
    const from = { x: e.clientX, y: e.clientY, w: box.width, h: box.height };
    let last: Size | null = null;
    follow(
      (m) => {
        last = fitSize({ w: from.w + m.clientX - from.x, h: from.h + m.clientY - from.y });
        setSize(last);
      },
      () => last && save(SIZE_KEY, last),
    );
  };

  const sz = size ? fitSize(size) : null;
  const at = pos ? fitPos(pos, sz?.w ?? WIDTH) : null;
  return (
    <aside
      ref={el}
      className="pane"
      onPointerDown={press}
      style={{
        ...(at && {
          left: at.x,
          top: at.y,
          right: "auto",
          maxHeight: `calc(100% - ${at.y}px - var(--aurora-space-sm))`,
        }),
        ...(sz && { width: sz.w, height: sz.h }),
      }}
    >
      <div className="pane-body">
        <Inspector />
      </div>
      <span
        className="pane-grip"
        onPointerDown={grip}
        title={t("大きさを変える")}
        aria-hidden="true"
      />
    </aside>
  );
}
