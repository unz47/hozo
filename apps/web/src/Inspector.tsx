// 選んだ部品の詳細を編集する。チェックを入れた項目は、キャンバスの部品にも表示する。
//
// 上の項目はよく使うものの手書き（parts.ts の FIELDS）。その下に、CFN のスキーマから作ったすべての項目（CfnFields.tsx）を出す。

import type { Edge } from "@xyflow/react";
import { useRef } from "react";
import { CfnFields } from "./CfnFields";
import { type Access, hasAccess, useFindings } from "./engine";
import { useT } from "./i18n";
import { PartIcon } from "./icons";
import { FIELDS, type Field, PARTS, titleOf, type Value } from "./parts";
import { type HNode, type Snap, useStore, withData } from "./store";

const st = useStore.getState;

/** すぐ確定する変更（チェック、選択肢）。1 回で undo の 1 手になる。 */
function change(id: string, f: (d: HNode["data"]) => HNode["data"]) {
  const before = st().snap();
  st().setNodes((ns) => ns.map((n) => (n.id === id ? withData(n, f(n.data)) : n)));
  st().commit(before);
}

function Row({ node, field }: { node: HNode; field: Field }) {
  const { id, data } = node;
  const value: Value = data.props[field.key] ?? field.init;
  const shown = data.show.includes(field.key);
  const inputId = `f-${id}-${field.key}`;
  // 文字の入力は、欄に入ってから出るまでを undo の 1 手にする
  const typing = useRef<Snap | null>(null);
  const t = useT();
  const set = (v: Value) => (d: HNode["data"]) => ({ ...d, props: { ...d.props, [field.key]: v } });
  const type = (v: string) =>
    st().setNodes((ns) => ns.map((n) => (n.id === id ? withData(n, set(v)(n.data)) : n)));

  return (
    <div className="field">
      {field.key === "name" ? (
        <span className="field-show" />
      ) : (
        <input
          type="checkbox"
          className="field-show"
          checked={shown}
          title={t("部品に表示")}
          aria-label={t("{label}を部品に表示", { label: t(field.label) })}
          onChange={(e) =>
            change(id, (d) => ({
              ...d,
              show: e.target.checked
                ? [...d.show, field.key]
                : d.show.filter((k) => k !== field.key),
            }))
          }
        />
      )}
      <label htmlFor={inputId}>{t(field.label)}</label>
      {field.type === "toggle" ? (
        <input
          id={inputId}
          type="checkbox"
          role="switch"
          aria-checked={value === true}
          className="field-toggle"
          checked={value === true}
          onChange={(e) => change(id, set(e.target.checked))}
        />
      ) : field.type === "select" ? (
        <select
          id={inputId}
          value={String(value)}
          onChange={(e) => change(id, set(e.target.value))}
        >
          {field.options?.map((o) => (
            <option key={o} value={o}>
              {t(o)}
            </option>
          ))}
        </select>
      ) : (
        <span className="field-input">
          <input
            id={inputId}
            type={field.type === "number" ? "number" : "text"}
            value={String(value)}
            placeholder={field.key === "name" ? t(PARTS[data.kind].name) : undefined}
            spellCheck={false}
            autoComplete="off"
            onFocus={() => {
              typing.current = st().snap();
            }}
            onChange={(e) => type(e.target.value)}
            onBlur={() => {
              if (typing.current) st().commit(typing.current);
              typing.current = null;
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") e.currentTarget.blur();
            }}
          />
          {field.unit && <small>{t(field.unit)}</small>}
        </span>
      )}
    </div>
  );
}

const ACCESS: { value: Access; label: string }[] = [
  { value: "both", label: "読む・書く" },
  { value: "read", label: "読むだけ" },
  { value: "write", label: "書くだけ" },
];

/** 選んだ線の詳細。関数からテーブル・バケットへの線は、何をするかを選べる。 */
function EdgeInspector({ edge }: { edge: Edge }) {
  const t = useT();
  const ends = useStore((s) => {
    const a = s.nodes.find((n) => n.id === edge.source);
    const b = s.nodes.find((n) => n.id === edge.target);
    return a && b
      ? `${a.data.kind}|${titleOf(a.data).title}|${b.data.kind}|${titleOf(b.data).title}`
      : "";
  });
  if (!ends) return null;
  const [fromKind, from, toKind, to] = ends.split("|");
  const access = (edge.data?.access as Access | undefined) ?? "both";
  const pick = (value: Access) => {
    const before = st().snap();
    st().setEdges((es) =>
      es.map((e) => (e.id === edge.id ? { ...e, data: { ...e.data, access: value } } : e)),
    );
    st().commit(before);
  };
  return (
    <section className="inspector" aria-label={t("線の詳細")}>
      <h2>
        {from} <span className="arrow">→</span> {to}
      </h2>
      {hasAccess(fromKind, toKind) ? (
        <div className="field">
          <span className="field-show" />
          <label htmlFor="f-access">{t("できること")}</label>
          <select id="f-access" value={access} onChange={(e) => pick(e.target.value as Access)}>
            {ACCESS.map((a) => (
              <option key={a.value} value={a.value}>
                {t(a.label)}
              </option>
            ))}
          </select>
        </div>
      ) : (
        <p className="empty">{t("この線に、選べる項目はありません。")}</p>
      )}
    </section>
  );
}

/** 選んだ部品の危険箇所。なぜ危ないかと、どう直すかを、項目の上に出す。 */
function Risks({ id }: { id: string }) {
  const t = useT();
  const list = useFindings((s) => s.list);
  const mine = list.filter((f) => f.ids[0] === id);
  if (mine.length === 0) return null;
  return (
    <ul className="risks" aria-label={t("危険箇所")}>
      {mine.map((f) => (
        <li key={f.rule} className={f.level}>
          <strong>
            <span className={`risk-mark ${f.level}`} aria-hidden="true">
              !
            </span>
            {f.title}
          </strong>
          <p>{f.why}</p>
          <p className="risk-fix">{f.fix}</p>
        </li>
      ))}
    </ul>
  );
}

export function Inspector() {
  const t = useT();
  const edge = useStore((s) => {
    if (s.nodes.some((n) => n.selected)) return null;
    const sel = s.edges.filter((e) => e.selected);
    return sel.length === 1 ? sel[0] : null;
  });
  // 部品を動かしている間は描き直さないよう、選ばれている部品の中身が変わったときだけ受け取る
  const picked = useStore((s) => {
    const sel = s.nodes.filter((n) => n.selected);
    return sel.length === 1 ? sel[0] : null;
  });
  const key = picked ? `${picked.id}|${JSON.stringify(picked.data)}` : "";
  const last = useRef<{ key: string; node: HNode | null }>({ key: "", node: null });
  if (last.current.key !== key) last.current = { key, node: picked };
  const node = last.current.node;
  if (edge) return <EdgeInspector edge={edge} />;
  if (!node || FIELDS[node.data.kind].length === 0) return null;
  return (
    <section className="inspector" aria-label={t("詳細")}>
      <h2>
        <PartIcon kind={node.data.kind} size={18} data={node.data} />
        {t(PARTS[node.data.kind].name)}
      </h2>
      <Risks id={node.id} />
      <div className="field field-head">
        <span className="field-show">{t("表示")}</span>
        <span>{t("項目")}</span>
      </div>
      {FIELDS[node.data.kind].map((f) => (
        <Row key={`${node.id}-${f.key}`} node={node} field={f} />
      ))}
      <CfnFields node={node} />
    </section>
  );
}
