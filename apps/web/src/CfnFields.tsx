// 詳細設計：部品のリソースの、CloudFormation のプロパティをすべて編集できる欄。
//
// 欄は CFN のリソーススキーマ（src/cfn-schema.json、scripts/cfn-schema.mjs で作る）から自動で作る。
// 書いた値は、主なリソースなら部品の `data.cfn`、付随するリソース（ロール、タスク定義、リスナーなど）なら
// `data.cfnParts[論理 ID の残り]` に入り、エンジン（packages/engine/src/overrides.rs）がリソースに重ねる。
// 図の線や箱で決まる値（ほかのリソースを指すもの）は、書いても変わらず、お知らせで知らせる。

import { useMemo, useRef, useState } from "react";
import schema from "./cfn-schema.json";
import { useResources } from "./engine";
import { useT } from "./i18n";
import type { PartData } from "./parts";
import { type HNode, type Snap, useStore } from "./store";

interface Prop {
  /** 名前 */
  n: string;
  /** 型（string・integer・number・boolean・object・array） */
  t: string;
  /** 選択肢 */
  e?: string[];
  /** 変えると作り直しになる */
  c?: 1;
  min?: number;
  max?: number;
}

const SCHEMA = schema as Record<string, Prop[]>;

/** 部品の主なリソースの種類（エンジンの各部品の `{id}` のリソースと同じ）。 */
export function mainType(data: PartData): string | null {
  switch (data.kind) {
    case "rds":
      return String(data.props.engine ?? "").startsWith("Aurora")
        ? "AWS::RDS::DBCluster"
        : "AWS::RDS::DBInstance";
    case "elasticache":
      return data.props.engine === "Memcached"
        ? "AWS::ElastiCache::CacheCluster"
        : "AWS::ElastiCache::ReplicationGroup";
    default:
      return (
        (
          {
            lambda: "AWS::Lambda::Function",
            dynamodb: "AWS::DynamoDB::Table",
            s3: "AWS::S3::Bucket",
            sqs: "AWS::SQS::Queue",
            sns: "AWS::SNS::Topic",
            eventbridge: "AWS::Events::EventBus",
            apigw: "AWS::ApiGatewayV2::Api",
            cognito: "AWS::Cognito::UserPool",
            stepfunctions: "AWS::StepFunctions::StateMachine",
            kinesis: "AWS::Kinesis::Stream",
            firehose: "AWS::KinesisFirehose::DeliveryStream",
            cloudfront: "AWS::CloudFront::Distribution",
            route53: "AWS::Route53::HostedZone",
            waf: "AWS::WAFv2::WebACL",
            appsync: "AWS::AppSync::GraphQLApi",
            secrets: "AWS::SecretsManager::Secret",
            ses: "AWS::SES::EmailIdentity",
            apprunner: "AWS::AppRunner::Service",
            vpc: "AWS::EC2::VPC",
            subnet: "AWS::EC2::Subnet",
            natgw: "AWS::EC2::NatGateway",
            alb: "AWS::ElasticLoadBalancingV2::LoadBalancer",
            ecs: "AWS::ECS::Service",
            ec2: "AWS::EC2::Instance",
            opensearch: "AWS::OpenSearchService::Domain",
            efs: "AWS::EFS::FileSystem",
          } as Record<string, string>
        )[data.kind] ?? null
      );
  }
}

const st = useStore.getState;

/** 書きこみ先：主なリソースは ""、付随するリソースは論理 ID の残り（`Role` など）。 */
type Target = string;

function valuesOf(node: HNode, target: Target): Record<string, unknown> | undefined {
  return target ? node.data.cfnParts?.[target] : node.data.cfn;
}

/** 1 つのプロパティを書きかえる（`undefined` で消す）。commit すると undo の 1 手になる。 */
function write(id: string, target: Target, name: string, value: unknown, commit?: Snap) {
  st().setNodes((ns) =>
    ns.map((n) => {
      if (n.id !== id) return n;
      const values = { ...(valuesOf(n, target) ?? {}) };
      if (value === undefined) delete values[name];
      else values[name] = value;
      if (!target) return { ...n, data: { ...n.data, cfn: values } };
      const parts = { ...(n.data.cfnParts ?? {}) };
      if (Object.keys(values).length) parts[target] = values;
      else delete parts[target];
      return { ...n, data: { ...n.data, cfnParts: parts } };
    }),
  );
  if (commit) st().commit(commit);
}

function PropRow({ node, prop, target }: { node: HNode; prop: Prop; target: Target }) {
  const t = useT();
  const value = valuesOf(node, target)?.[prop.n];
  const id = `cfn-${node.id}-${target}-${prop.n}`;
  const typing = useRef<Snap | null>(null);
  const structured = prop.t === "object" || prop.t === "array";
  // 構造のある値は JSON で書く。読めるようになるまでは、書きかけとして手元に置く
  const [draft, setDraft] = useState<string | null>(null);
  const shown =
    draft ??
    (value === undefined ? "" : structured ? JSON.stringify(value, null, 2) : String(value));
  const bad = structured && draft !== null && draft.trim() !== "" && !parses(draft);
  const now = (v: unknown) => write(node.id, target, prop.n, v, st().snap());
  const begin = () => {
    typing.current = st().snap();
  };
  const end = () => {
    if (typing.current) st().commit(typing.current);
    typing.current = null;
    setDraft(null);
  };

  let input: React.ReactNode;
  if (prop.t === "boolean") {
    input = (
      <select
        id={id}
        value={value === undefined ? "" : String(value)}
        onChange={(e) => now(e.target.value === "" ? undefined : e.target.value === "true")}
      >
        <option value="">{t("書かない")}</option>
        <option value="true">true</option>
        <option value="false">false</option>
      </select>
    );
  } else if (prop.e) {
    input = (
      <select
        id={id}
        value={value === undefined ? "" : String(value)}
        onChange={(e) => now(e.target.value || undefined)}
      >
        <option value="">{t("書かない")}</option>
        {prop.e.map((o) => (
          <option key={o}>{o}</option>
        ))}
      </select>
    );
  } else if (structured) {
    input = (
      <textarea
        id={id}
        className={`cfn-json nodrag nowheel ${bad ? "bad" : ""}`}
        value={shown}
        placeholder={prop.t === "array" ? "[ ]" : "{ }"}
        spellCheck={false}
        rows={Math.min(8, Math.max(2, shown.split("\n").length))}
        onFocus={begin}
        onChange={(e) => {
          const text = e.target.value;
          setDraft(text);
          if (text.trim() === "") write(node.id, target, prop.n, undefined);
          else if (parses(text)) write(node.id, target, prop.n, JSON.parse(text));
        }}
        onBlur={end}
        aria-invalid={bad}
      />
    );
  } else {
    const numeric = prop.t === "integer" || prop.t === "number";
    input = (
      <input
        id={id}
        type={numeric ? "number" : "text"}
        min={prop.min}
        max={prop.max}
        value={shown}
        spellCheck={false}
        autoComplete="off"
        onFocus={begin}
        onChange={(e) => {
          const text = e.target.value;
          if (text === "") write(node.id, target, prop.n, undefined);
          else write(node.id, target, prop.n, numeric ? Number(text) : text);
        }}
        onBlur={end}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
        }}
      />
    );
  }

  return (
    <div className={`cfn-row ${value !== undefined ? "set" : ""} ${structured ? "wide" : ""}`}>
      <label htmlFor={id}>
        <code>{prop.n}</code>
        {prop.c && (
          <small title={t("変えると、リソースが作り直しになります")}>{t("作り直し")}</small>
        )}
      </label>
      {input}
      {bad && <small className="cfn-bad">{t("JSON として読めません")}</small>}
    </div>
  );
}

function parses(text: string) {
  try {
    JSON.parse(text);
    return true;
  } catch {
    return false;
  }
}

/** 選んだ部品の、CloudFormation のすべてのプロパティ。最初は畳んでおく。 */
export function CfnFields({ node }: { node: HNode }) {
  const t = useT();
  const main = mainType(node.data);
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [target, setTarget] = useState<Target>("");
  // 部品が出したリソース（線から出たものは除く）。主なリソースの論理 ID で始まるもの
  const resources = useResources((s) => s.list);
  const owned = useMemo(() => {
    const mine = resources.filter((r) => r.owners.includes(node.id));
    const head = mine.filter((r) => r.type === main).sort((a, b) => a.id.length - b.id.length)[0];
    if (!head) return [];
    return mine
      .filter((r) => r.id !== head.id && r.id.startsWith(head.id) && SCHEMA[r.type]?.length)
      .map((r) => ({ suffix: r.id.slice(head.id.length), type: r.type, id: r.id }));
  }, [resources, node.id, main]);
  // 選んでいたリソースが図から消えたら、主なリソースに戻す
  const current = owned.find((o) => o.suffix === target);
  const suffix = current ? target : "";
  const type = current ? current.type : main;
  const props = type ? (SCHEMA[type] ?? []) : [];
  const values = valuesOf(node, suffix);
  const set =
    Object.keys(node.data.cfn ?? {}).length +
    Object.values(node.data.cfnParts ?? {}).reduce((a, v) => a + Object.keys(v).length, 0);
  const shown = useMemo(() => {
    const q = query.trim().toLowerCase();
    const hit = props.filter((p) => !q || p.n.toLowerCase().includes(q));
    // 書いた項目を先に
    return [...hit].sort(
      (a, b) => Number(values?.[b.n] !== undefined) - Number(values?.[a.n] !== undefined),
    );
  }, [props, query, values]);
  if (!main || (SCHEMA[main] ?? []).length === 0) return null;
  return (
    <section className="cfn">
      <button
        type="button"
        className="cfn-toggle"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        {t("すべての項目")}
        <code>{main}</code>
        <small>{set ? t("{n} 件を設定", { n: set }) : (SCHEMA[main] ?? []).length}</small>
      </button>
      {open && (
        <>
          {owned.length > 0 && (
            <select
              className="cfn-target"
              aria-label={t("書きかえるリソース")}
              value={suffix}
              onChange={(e) => setTarget(e.target.value)}
            >
              <option value="">
                {t("この部品")}（{main}）
              </option>
              {owned.map((o) => {
                const n = Object.keys(node.data.cfnParts?.[o.suffix] ?? {}).length;
                return (
                  <option key={o.suffix} value={o.suffix}>
                    {o.id}（{o.type}）{n ? ` ・${t("{n} 件を設定", { n })}` : ""}
                  </option>
                );
              })}
            </select>
          )}
          <input
            type="search"
            className="cfn-search"
            placeholder={t("プロパティを探す")}
            aria-label={t("プロパティを探す")}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          {shown.map((p) => (
            <PropRow key={`${node.id}-${suffix}-${p.n}`} node={node} prop={p} target={suffix} />
          ))}
        </>
      )}
    </section>
  );
}
