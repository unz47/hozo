// 感想を送る。上の帯のボタンから小さな窓を開き、書いた文だけを Hozo Cloud に送る（docs/cloud-api.md）。
// 図は送らない。つなぐ先（VITE_HOZO_CLOUD_URL）がないビルドでは、ボタンも出さない。

import { useRef, useState } from "react";
import { CLOUD_URL } from "./cloud";
import { t, useLang } from "./i18n";
import { FeedbackIcon } from "./icons";
import { useStore } from "./store";

/** 書ける文字数（サーバーと同じ）。 */
export const MAX_FEEDBACK = 1000;

export function Feedback() {
  const box = useRef<HTMLDialogElement>(null);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  if (!CLOUD_URL) return null;

  const close = () => box.current?.close();
  const send = async () => {
    if (!text.trim() || busy) return;
    setBusy(true);
    const say = useStore.getState().say;
    try {
      const res = await fetch(`${CLOUD_URL}/feedback`, {
        method: "POST",
        // text/plain ならプリフライトがいらない（/pv と同じ）
        headers: { "content-type": "text/plain;charset=UTF-8" },
        body: JSON.stringify({ text, lang: useLang.getState().lang }),
      });
      if (res.status === 204) {
        setText("");
        close();
        say(t("感想を送りました。ありがとうございます"), "ok");
      } else if (res.status === 429) {
        say(t("今日はこれ以上送れません"), "no");
      } else {
        say(t("送れませんでした"), "no");
      }
    } catch {
      say(t("送れませんでした"), "no");
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <button
        type="button"
        onClick={() => box.current?.showModal()}
        title={t("感想を送る")}
        aria-label={t("感想を送る")}
      >
        <FeedbackIcon />
      </button>
      <dialog ref={box} className="feedback" aria-labelledby="feedback-title">
        <form
          method="dialog"
          onSubmit={(e) => {
            e.preventDefault();
            send();
          }}
        >
          <h2 id="feedback-title">{t("感想を送る")}</h2>
          <p>{t("書いた文だけが届きます。図は送りません。返信はできません。")}</p>
          <textarea
            value={text}
            maxLength={MAX_FEEDBACK}
            rows={6}
            onChange={(e) => setText(e.target.value)}
            placeholder={t("使いにくかったところ、ほしい部品など")}
            aria-label={t("感想")}
          />
          <div className="feedback-actions">
            <span className="feedback-count">
              {text.length} / {MAX_FEEDBACK}
            </span>
            <button type="button" className="ai-link" onClick={close}>
              {t("やめる")}
            </button>
            <button type="submit" className="ai-primary" disabled={!text.trim() || busy}>
              {t("送信する")}
            </button>
          </div>
        </form>
      </dialog>
    </>
  );
}
