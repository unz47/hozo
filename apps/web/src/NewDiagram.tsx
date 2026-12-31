// 新しい図。上の帯のボタンから窓を開き、空の図か、見本の図（public/examples）を選んで始める。
// 見本は窓を開いたときに一度だけ取ってきて、縮図を描く。選ぶと今の図と置きかわり、元に戻すで戻せる。

import { useRef, useState } from "react";
import { fetchExample } from "./diagram";
import { absOf } from "./geometry";
import { useT } from "./i18n";
import { NewIcon } from "./icons";
import { PARTS, type PartKind } from "./parts";
import type { HNode, Snap } from "./store";

/** 見本の図。name は public/examples/<name>.json と ?example=<name> の名前。 */
export const PRESETS = [
  { name: "serverless-api", title: "サーバーレス API", flow: "API Gateway → Lambda → DynamoDB" },
  { name: "static-site", title: "静的サイト", flow: "Route 53 → CloudFront → S3" },
  { name: "three-tier", title: "3 層の Web アプリ", flow: "ALB → ECS → RDS" },
  { name: "fan-out", title: "SNS と SQS のファンアウト", flow: "SNS → SQS → Lambda" },
  {
    name: "stream",
    title: "ストリームの取りこみ",
    flow: "API Gateway → Kinesis → Lambda・Firehose",
  },
  { name: "genai-chat", title: "生成 AI のチャット", flow: "API Gateway → Lambda → Bedrock" },
] as const;

type Loaded = Record<string, Snap | "error">;

/** 図の縮図。箱は枠だけ、部品は角の丸い四角、線は部品の中心どうしを結ぶ。 */
function Thumb({ snap }: { snap: Snap }) {
  const nodes = snap.nodes as HNode[];
  const rects = nodes.map((n) => {
    const a = absOf(nodes, n.id);
    const box = PARTS[n.data.kind as PartKind]?.box ?? false;
    return { id: n.id, x: a.x, y: a.y, w: n.width ?? 180, h: n.height ?? 72, box };
  });
  if (!rects.length) return null;
  const x0 = Math.min(...rects.map((r) => r.x));
  const y0 = Math.min(...rects.map((r) => r.y));
  const x1 = Math.max(...rects.map((r) => r.x + r.w));
  const y1 = Math.max(...rects.map((r) => r.y + r.h));
  const at = new Map(rects.map((r) => [r.id, r]));
  return (
    <svg
      viewBox={`${x0 - 24} ${y0 - 24} ${x1 - x0 + 48} ${y1 - y0 + 48}`}
      preserveAspectRatio="xMidYMid meet"
      aria-hidden="true"
    >
      {rects
        .filter((r) => r.box)
        .map((r) => (
          <rect key={r.id} className="thumb-box" x={r.x} y={r.y} width={r.w} height={r.h} rx={14} />
        ))}
      {snap.edges.map((e) => {
        const a = at.get(e.source);
        const b = at.get(e.target);
        if (!a || !b) return null;
        return (
          <line
            key={e.id}
            x1={a.x + a.w / 2}
            y1={a.y + a.h / 2}
            x2={b.x + b.w / 2}
            y2={b.y + b.h / 2}
          />
        );
      })}
      {rects
        .filter((r) => !r.box)
        .map((r) => (
          <rect
            key={r.id}
            className="thumb-part"
            x={r.x}
            y={r.y}
            width={r.w}
            height={r.h}
            rx={12}
          />
        ))}
    </svg>
  );
}

export function NewDiagram({
  onBlank,
  onPreset,
}: {
  onBlank: () => void;
  onPreset: (snap: Snap, title: string) => void;
}) {
  const t = useT();
  const box = useRef<HTMLDialogElement>(null);
  const [loaded, setLoaded] = useState<Loaded>({});
  const asked = useRef(false);

  const open = () => {
    box.current?.showModal();
    if (asked.current) return;
    asked.current = true;
    for (const p of PRESETS) {
      fetchExample(p.name).then((read) =>
        setLoaded((l) => ({ ...l, [p.name]: "error" in read ? "error" : read })),
      );
    }
  };
  const close = () => box.current?.close();

  return (
    <>
      <button type="button" onClick={open} title={t("新しい図")} aria-label={t("新しい図")}>
        <NewIcon />
      </button>
      {/* biome-ignore lint/a11y/useKeyWithClickEvents: Esc already closes a modal dialog; the click only adds closing from the backdrop */}
      <dialog
        ref={box}
        className="presets"
        aria-labelledby="presets-title"
        // 窓の外（背景）を押したら閉じる
        onClick={(e) => e.target === e.currentTarget && close()}
      >
        <h2 id="presets-title">{t("新しい図")}</h2>
        <p>{t("空の図か、見本から始めます。今の図は、元に戻すで戻せます。")}</p>
        <ul className="preset-grid">
          <li>
            <button
              type="button"
              className="preset"
              onClick={() => {
                close();
                onBlank();
              }}
            >
              <span className="preset-thumb preset-blank">
                <NewIcon />
              </span>
              <strong>{t("空の図")}</strong>
              <span>{t("部品のない図")}</span>
            </button>
          </li>
          {PRESETS.map((p) => {
            const snap = loaded[p.name];
            const ready = snap && snap !== "error";
            return (
              <li key={p.name}>
                <button
                  type="button"
                  className="preset"
                  disabled={!ready}
                  onClick={() => {
                    if (!ready) return;
                    close();
                    onPreset(snap, t(p.title));
                  }}
                >
                  <span className="preset-thumb">
                    {ready ? (
                      <Thumb snap={snap} />
                    ) : (
                      <em>{snap === "error" ? t("読めませんでした") : "…"}</em>
                    )}
                  </span>
                  <strong>{t(p.title)}</strong>
                  <span>{p.flow}</span>
                </button>
              </li>
            );
          })}
        </ul>
      </dialog>
    </>
  );
}
