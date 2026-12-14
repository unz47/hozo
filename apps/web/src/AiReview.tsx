// AI レビュー（Hozo Cloud）の画面。チェックの欄の頭に置く。つなぐ先のないビルドでは出さない。
//
// 送る・待つ・提案を見る・適用する、までをこの欄の中で済ませる。適用は 1 手で、undo 1 回で戻る。

import { useEffect, useMemo, useRef } from "react";
import {
  affected,
  agree,
  applyProposal,
  CLOUD_URL,
  type CloudErrorCode,
  cancelReview,
  decline,
  describe,
  dismiss,
  JOIN_URL,
  loadMe,
  type Proposal,
  signIn,
  signOut,
  simulate,
  startReview,
  useCloud,
} from "./cloud";
import type { Finding, Output } from "./engine";
import { useLang, useT } from "./i18n";
import { useStore } from "./store";

const st = useStore.getState;
const glow = (ids: string[]) => useStore.setState({ glow: ids });

const ERRORS: Record<CloudErrorCode, string> = {
  bad_request:
    "Hozo Cloud が図を読み取れませんでした。ページを読みこみなおしてから、もう一度試してください。",
  auth: "ログインの期限が切れました。もう一度ログインしてください。",
  not_allowed: "このアカウントは、まだベータの対象に入っていません。",
  too_large: "図が大きすぎて送れません（300KB まで）。部品を減らしてから試してください。",
  limit: "今日の回数を使い切りました。日付が変わると、また使えます。",
  unavailable: "いまは使えません。しばらくしてから試してください。",
  login: "ログインできませんでした。もう一度試してください。",
  ai: "AI の答えが得られませんでした。少し待ってから、もう一度試してください。",
  timeout: "答えが返ってきませんでした。少し待ってから、もう一度試してください。",
  network: "Hozo Cloud につながりませんでした。通信を確かめてから、もう一度試してください。",
  server: "Hozo Cloud で問題が起きました。少し待ってから、もう一度試してください。",
};

function ErrorLine({ code, resetAt }: { code: CloudErrorCode; resetAt?: string }) {
  const t = useT();
  const lang = useLang((s) => s.lang);
  const at = resetAt ? new Date(resetAt) : null;
  const text =
    code === "limit" && at && !Number.isNaN(at.getTime())
      ? t("今日の回数を使い切りました。{at} から、また使えます。", {
          at: at.toLocaleString(lang === "ja" ? "ja-JP" : "en-US", {
            month: "numeric",
            day: "numeric",
            hour: "2-digit",
            minute: "2-digit",
          }),
        })
      : t(ERRORS[code]);
  return (
    <p className="ai-note" role="status">
      {text}
      {code === "not_allowed" && JOIN_URL && (
        <>
          {" "}
          <a href={JOIN_URL} target="_blank" rel="noreferrer">
            {t("ベータに申しこむ")}
          </a>
        </>
      )}
    </p>
  );
}

/** 同意の確かめ。最初の 1 回だけ出す。 */
function Consent() {
  const t = useT();
  const ok = useRef<HTMLButtonElement>(null);
  useEffect(() => ok.current?.focus(), []);
  return (
    <div className="ai-consent">
      <p>
        {t(
          "図の中身（部品・線・項目の値・チェックの結果）を、Hozo Cloud を通して Anthropic の API に送ります。",
        )}
      </p>
      <div className="ai-actions">
        <button type="button" className="ai-primary" ref={ok} onClick={agree}>
          {t("同意して送る")}
        </button>
        <button type="button" onClick={decline}>
          {t("やめる")}
        </button>
      </div>
    </div>
  );
}

function Card({ p, out }: { p: Proposal; out: Output }) {
  const t = useT();
  const lang = useLang((s) => s.lang);
  // 控えの列は、確定したときだけ変わる（ドラッグの途中では変わらない）
  const past = useStore((s) => s.past);
  const before = useCloud((s) => s.applied[p.id]);
  const off = useCloud((s) => s.dismissed.includes(p.id));
  const applied = !!before && past.includes(before);
  // 図の中身が変わったときだけ確かめなおす（生成結果 out は、中身が変わったときだけ新しくなる。out・past・lang は合図）
  const check = useMemo(() => simulate(p, st().nodes, st().edges), [p, out, past, lang]);
  const lines = useMemo(() => describe(p, st().nodes, st().edges), [p, out, lang]);
  const ids = useMemo(() => affected(p, st().nodes, st().edges), [p, out]);
  const level = p.level === "danger" || p.level === "caution" ? p.level : "";

  if (off) {
    return (
      <li className="ai-card off">
        <span>{p.title}</span>
        <small>{t("見送りました")}</small>
        <button type="button" className="ai-link" onClick={() => dismiss(p.id, false)}>
          {t("戻す")}
        </button>
      </li>
    );
  }
  return (
    <li
      className={`ai-card ${applied ? "applied" : ""}`}
      onPointerEnter={() => glow(ids)}
      onPointerLeave={() => glow([])}
      onFocus={() => glow(ids)}
      onBlur={() => glow([])}
    >
      <strong>
        {level && (
          <span className={`risk-mark ${level}`} aria-hidden="true">
            !
          </span>
        )}
        {p.title}
      </strong>
      <p>{p.why}</p>
      <ul className="ai-ops">
        {lines.map((line, i) => (
          <li key={i}>{line}</li>
        ))}
      </ul>
      {applied ? (
        <p className="ai-state" role="status">
          {t("適用しました")}
        </p>
      ) : !check.ok ? (
        <p className="ai-state">{t("適用できません：{reason}", { reason: check.reason })}</p>
      ) : null}
      {!applied && (
        <div className="ai-actions">
          <button
            type="button"
            className="ai-primary"
            disabled={!check.ok}
            onClick={() => applyProposal(p)}
          >
            {t("適用")}
          </button>
          <button type="button" onClick={() => dismiss(p.id, true)}>
            {t("見送る")}
          </button>
        </div>
      )}
    </li>
  );
}

/** AI レビューの欄（チェックの欄の頭）。 */
export function AiPanel({ out }: { out: Output }) {
  const t = useT();
  const { token, me, asking, busy, result, error } = useCloud();
  useEffect(() => {
    if (token && !me) void loadMe();
  }, [token, me]);
  if (!CLOUD_URL) return null;
  const spent = me?.remainingToday === 0;
  // ベータの対象外なら、送るボタンは出さず、申しこみを案内する
  const outside = error?.code === "not_allowed";

  return (
    <section className="ai" aria-label={t("AI レビュー")}>
      <header className="ai-head">
        <h3>{t("AI レビュー")}</h3>
        {token && me && (
          <span className="ai-me">
            {t("{login}・今日あと {n} 回", { login: me.login, n: me.remainingToday })}
          </span>
        )}
        {token && (
          <button type="button" className="ai-link" onClick={signOut}>
            {t("ログアウト")}
          </button>
        )}
      </header>
      {!token ? (
        <button type="button" className="ai-primary" onClick={signIn}>
          {t("GitHub でログイン")}
        </button>
      ) : asking ? (
        <Consent />
      ) : busy ? (
        <div className="ai-busy" role="status">
          <span className="ai-wait" aria-hidden="true" />
          <span>
            {busy.about
              ? t("AI が「{a}」の直し方を考えています。1 分ほどかかることがあります。", {
                  a: busy.about,
                })
              : t("AI が図を見ています。1 分ほどかかることがあります。")}
          </span>
          <button type="button" onClick={cancelReview}>
            {t("やめる")}
          </button>
        </div>
      ) : outside ? null : (
        <button
          type="button"
          className="ai-primary"
          disabled={spent}
          onClick={() => void startReview()}
        >
          {t("図全体を AI に見てもらう")}
        </button>
      )}
      {error && !busy && <ErrorLine code={error.code} resetAt={error.resetAt} />}
      {result && !busy && (
        <div className="ai-result">
          {result.about && <h4>{t("「{a}」について", { a: result.about })}</h4>}
          <p className="ai-summary">{result.review.summary}</p>
          {result.review.proposals.length === 0 ? (
            <p className="ai-note">{t("直す提案はありませんでした。")}</p>
          ) : (
            <ul className="ai-cards">
              {result.review.proposals.map((p) => (
                <Card key={p.id} p={p} out={out} />
              ))}
            </ul>
          )}
        </div>
      )}
    </section>
  );
}

/** 指摘 1 つについて、AI に直し方を聞く。ログインしているときだけ出す。 */
export function AskAi({ f }: { f: Finding }) {
  const t = useT();
  const signedIn = useCloud((s) => !!s.token);
  const waiting = useCloud((s) => !!s.busy || !!s.asking);
  const spent = useCloud((s) => s.me?.remainingToday === 0);
  if (!CLOUD_URL || !signedIn) return null;
  return (
    <button
      type="button"
      className="ai-ask"
      disabled={waiting || spent}
      onClick={(e) => {
        void startReview(`${f.rule}|${f.ids[0]}`, f.title);
        e.currentTarget.closest(".risk-list")?.querySelector(".ai")?.scrollIntoView({
          block: "nearest",
        });
      }}
    >
      {t("AI に直し方を聞く")}
    </button>
  );
}
