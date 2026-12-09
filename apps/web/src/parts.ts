// 部品の一覧と、「どれとどれがはまるか」「どの箱に入るか」の決まり。
// 手で定義するのはここだけ、という本番の方針をそのまま試す。

import { t } from "./i18n";

export type PartKind =
  | "user"
  | "device"
  | "external"
  | "note"
  | "route53"
  | "cloudfront"
  | "apigw"
  | "appsync"
  | "alb"
  | "lambda"
  | "ecs"
  | "ec2"
  | "apprunner"
  | "stepfunctions"
  | "dynamodb"
  | "s3"
  | "rds"
  | "elasticache"
  | "opensearch"
  | "efs"
  | "sqs"
  | "sns"
  | "eventbridge"
  | "kinesis"
  | "firehose"
  | "ses"
  | "waf"
  | "cognito"
  | "secrets"
  | "bedrock"
  | "vpc"
  | "subnet"
  | "natgw";

export const PIECE = { w: 180, h: 72, minW: 120 } as const;

export const BOX_SIZE: Record<"vpc" | "subnet", { w: number; h: number }> = {
  vpc: { w: 530, h: 370 },
  subnet: { w: 260, h: 240 },
};

/** 箱をこれより小さくはできない。 */
export const MIN_BOX: Record<"vpc" | "subnet", { w: number; h: number }> = {
  vpc: { w: 240, h: 160 },
  subnet: { w: 200, h: 132 },
};

/** メモの大きさ。 */
export const NOTE = { w: 204, h: 108, minW: 120, minH: 60 } as const;

export interface PartDef {
  name: string;
  sub: string;
  box: boolean;
}

/** AWS の外にいるもの。図には出るが、コードには出さない。 */
export const OUTSIDE: PartKind[] = ["user", "device", "external"];

export const PARTS: Record<PartKind, PartDef> = {
  user: { name: "ユーザー", sub: "利用者", box: false },
  device: { name: "端末", sub: "アプリ・機器", box: false },
  external: { name: "外部システム", sub: "AWS の外", box: false },
  note: { name: "メモ", sub: "自由に書く", box: false },
  route53: { name: "Route 53", sub: "DNS", box: false },
  cloudfront: { name: "CloudFront", sub: "配信", box: false },
  apigw: { name: "API Gateway", sub: "API", box: false },
  appsync: { name: "AppSync", sub: "GraphQL", box: false },
  alb: { name: "ALB", sub: "ロードバランサー", box: false },
  lambda: { name: "Lambda", sub: "関数", box: false },
  ecs: { name: "ECS", sub: "コンテナ", box: false },
  ec2: { name: "EC2", sub: "サーバー", box: false },
  apprunner: { name: "App Runner", sub: "コンテナ", box: false },
  stepfunctions: { name: "Step Functions", sub: "ワークフロー", box: false },
  dynamodb: { name: "DynamoDB", sub: "テーブル", box: false },
  s3: { name: "S3", sub: "バケット", box: false },
  rds: { name: "RDS", sub: "データベース", box: false },
  elasticache: { name: "ElastiCache", sub: "キャッシュ", box: false },
  opensearch: { name: "OpenSearch", sub: "検索", box: false },
  efs: { name: "EFS", sub: "ファイル", box: false },
  sqs: { name: "SQS", sub: "キュー", box: false },
  sns: { name: "SNS", sub: "トピック", box: false },
  eventbridge: { name: "EventBridge", sub: "イベント", box: false },
  kinesis: { name: "Kinesis", sub: "ストリーム", box: false },
  firehose: { name: "Firehose", sub: "配送", box: false },
  ses: { name: "SES", sub: "メール", box: false },
  waf: { name: "WAF", sub: "ファイアウォール", box: false },
  cognito: { name: "Cognito", sub: "認証", box: false },
  secrets: { name: "Secrets Manager", sub: "秘密の値", box: false },
  bedrock: { name: "Bedrock", sub: "生成 AI", box: false },
  vpc: { name: "VPC", sub: "ネットワーク", box: true },
  subnet: { name: "サブネット", sub: "区画", box: true },
  natgw: { name: "NAT ゲートウェイ", sub: "外への出口", box: false },
};

/** 部品の一覧での並び。 */
export const GROUPS: { label: string; kinds: PartKind[] }[] = [
  { label: "外側", kinds: ["user", "device", "external"] },
  { label: "入口", kinds: ["route53", "cloudfront", "apigw", "appsync", "alb"] },
  // App Runner は AWS がメンテナンスモードにしたので、一覧には出さない（2026-12-05）。読みこんだ図の中にあれば、そのまま扱う
  { label: "処理", kinds: ["lambda", "ecs", "ec2", "stepfunctions"] },
  { label: "データ", kinds: ["dynamodb", "s3", "rds", "elasticache", "opensearch", "efs"] },
  { label: "連携", kinds: ["sqs", "sns", "eventbridge", "kinesis", "firehose", "ses"] },
  { label: "守る", kinds: ["waf", "cognito", "secrets"] },
  { label: "AI", kinds: ["bedrock"] },
  { label: "ネットワーク", kinds: ["vpc", "subnet", "natgw"] },
  { label: "書きこみ", kinds: ["note"] },
];

export type Verdict = { ok: true } | { ok: false; why: string; fix: string };

/** 栓から線を出せる相手。左の部品から、右の部品へ。 */
/** 処理の部品（関数・コンテナ・サーバー）が、共通してつなげる相手。 */
const FROM_COMPUTE: PartKind[] = [
  "dynamodb",
  "s3",
  "rds",
  "elasticache",
  "opensearch",
  "sqs",
  "sns",
  "eventbridge",
  "kinesis",
  "firehose",
  "ses",
  "stepfunctions",
  "secrets",
  "bedrock",
  "external",
];
const ENTRY: PartKind[] = ["route53", "cloudfront", "apigw", "appsync", "alb"];
export const TARGETS: Partial<Record<PartKind, PartKind[]>> = {
  user: [...ENTRY, "cognito"],
  device: [...ENTRY, "cognito"],
  external: ["apigw", "alb", "eventbridge"],
  route53: ["cloudfront", "apigw", "appsync", "alb"],
  waf: ["cloudfront", "appsync", "alb"],
  cloudfront: ["s3", "apigw", "alb"],
  apigw: ["lambda", "sqs", "stepfunctions", "kinesis", "cognito"],
  appsync: ["lambda", "dynamodb", "rds", "cognito"],
  alb: ["ecs", "ec2", "lambda"],
  cognito: ["lambda"],
  lambda: [...FROM_COMPUTE, "efs", "lambda"],
  ecs: [...FROM_COMPUTE, "efs"],
  ec2: [...FROM_COMPUTE, "efs"],
  // App Runner は VPC の外で動くので、VPC の中の相手には届かない
  apprunner: FROM_COMPUTE.filter((k) => !["rds", "elasticache", "opensearch"].includes(k)),
  stepfunctions: ["lambda", "ecs", "dynamodb", "sqs", "sns", "eventbridge", "bedrock"],
  dynamodb: ["lambda", "kinesis"],
  s3: ["lambda", "sqs", "sns", "eventbridge"],
  sqs: ["lambda"],
  sns: ["lambda", "sqs", "firehose"],
  eventbridge: ["lambda", "sqs", "sns", "stepfunctions", "kinesis", "firehose", "external"],
  kinesis: ["lambda", "firehose"],
  firehose: ["s3", "opensearch"],
  ses: ["s3", "sns", "lambda"],
  natgw: ["external"],
};
const goes = (a: PartKind, b: PartKind) => TARGETS[a]?.includes(b) ?? false;

/**
 * 引けそうに見えるが、AWS の制約でコードにできない線。ふつうの案内より先に、具体的な理由と直し方を返す。
 * エンジン（packages/engine）は、こうした線が届いてもお知らせに出すだけで、壊れたコードは出さない。
 */
const NOPE: Partial<Record<string, { why: string; fix: string }>> = {
  "waf>apigw": {
    why: "WAF は、HTTP API には付けられません。",
    fix: "API Gateway の手前に CloudFront を置き、WAF を CloudFront につないでください。",
  },
  "route53>apprunner": {
    why: "App Runner の独自ドメインは、テンプレートでは設定できません。",
    fix: "App Runner のコンソールで、ドメインを関連付けてください。",
  },
  "alb>cognito": {
    why: "ロードバランサーでの認証は HTTPS でしか使えず、証明書をまだ図で指定できません。",
    fix: "認証が要るなら、API Gateway を入口にして Cognito へつないでください。",
  },
  "appsync>opensearch": {
    why: "AppSync は、VPC の中の OpenSearch を使えません。",
    fix: "あいだに {via} を挟むと、つながります。",
  },
  ...Object.fromEntries(
    (["rds", "elasticache", "opensearch"] as const).map((k) => [
      `apprunner>${k}`,
      {
        why: "App Runner は VPC の外で動くので、{b} に届きません。",
        fix: "サブネットの箱に ECS を置いて、そこからつないでください。",
      },
    ]),
  ),
};
const KINDS = Object.keys(PARTS) as PartKind[];

/** 線を出せる相手がいるか（いなければ栓を付けない）。 */
export const hasPeg = (kind: PartKind) => (TARGETS[kind]?.length ?? 0) > 0;
/** 線を受けられる相手がいるか（いなければ穴を付けない）。 */
export const hasHole = (kind: PartKind) => KINDS.some((k) => goes(k, kind));

/** source の栓から引いた線が、target の穴にはまるか。はまらないときは、理由と直し方を返す。 */
export function canConnect(source: PartKind, target: PartKind): Verdict {
  if (goes(source, target)) return { ok: true };
  const a = t(PARTS[source].name);
  const b = t(PARTS[target].name);
  const nope = NOPE[`${source}>${target}`];
  if (nope)
    return { ok: false, why: t(nope.why, { b }), fix: t(nope.fix, { via: t(PARTS.lambda.name) }) };
  const why = t("{a} から {b} へは、じかにはつながりません。", { a, b });
  if (goes(target, source)) {
    return {
      ok: false,
      why,
      fix: t("向きが逆です。{b} の栓から {a} の穴へ引くと、つながります。", { a, b }),
    };
  }
  // あいだに 1 つ挟めばつながるなら、それを案内する（Lambda を優先）
  const via = (["lambda", ...KINDS] as PartKind[]).find((m) => goes(source, m) && goes(m, target));
  if (via) {
    return {
      ok: false,
      why,
      fix: t("あいだに {via} を挟むと、つながります。", { via: t(PARTS[via].name) }),
    };
  }
  const outs = TARGETS[source] ?? [];
  return {
    ok: false,
    why,
    fix: outs.length
      ? t("{a} からつなげるのは、{list} です。", {
          a,
          list: outs.map((k) => t(PARTS[k].name)).join(t("、")),
        })
      : t("{a} は、線を受ける側の部品です。", { a }),
  };
}

/** サブネットの中で動く部品。 */
const IN_SUBNET: PartKind[] = [
  "lambda",
  "ecs",
  "ec2",
  "rds",
  "elasticache",
  "opensearch",
  "efs",
  "alb",
  "natgw",
];

/** child を box の中に置けるか。 */
export function canNest(child: PartKind, box: PartKind): Verdict {
  // メモはどの箱にも置ける（箱と一緒に動く）
  if (child === "note") return { ok: true };
  if (child === "subnet" && box === "vpc") return { ok: true };
  if (IN_SUBNET.includes(child) && box === "subnet") return { ok: true };
  if (IN_SUBNET.includes(child) && box === "vpc") {
    return {
      ok: false,
      why: t("{a} は、VPC にじかには置けません。", { a: t(PARTS[child].name) }),
      fix: t("サブネットの箱の中に落としてください。"),
    };
  }
  if (child === "subnet" && box === "subnet") {
    return {
      ok: false,
      why: t("サブネットの中に、サブネットは入りません。"),
      fix: t("VPC の箱のほうに落としてください。"),
    };
  }
  if (OUTSIDE.includes(child)) {
    return {
      ok: false,
      why: t("{a} は、AWS の外にいます。", { a: t(PARTS[child].name) }),
      fix: t("箱の外に置いて、入口の部品に線でつないでください。"),
    };
  }
  return {
    ok: false,
    why: t("{a} は、VPC の外で動く部品です。", { a: t(PARTS[child].name) }),
    fix: t("箱の外に置けば、そのままつなげます。"),
  };
}

// 部品の詳細。試作のための手書きで、本番では CFN のスキーマから自動で作る（ステップ 1）。

export type Value = string | boolean;

export interface Field {
  key: string;
  label: string;
  type: "text" | "number" | "select" | "toggle";
  options?: string[];
  unit?: string;
  init: Value;
}

const NAME: Field = { key: "name", label: "名前", type: "text", init: "" };

export const FIELDS: Record<PartKind, Field[]> = {
  lambda: [
    NAME,
    {
      key: "runtime",
      label: "ランタイム",
      type: "select",
      options: ["nodejs22.x", "python3.13", "java21", "provided.al2023"],
      init: "nodejs22.x",
    },
    { key: "memory", label: "メモリ", type: "number", unit: "MB", init: "128" },
    { key: "timeout", label: "タイムアウト", type: "number", unit: "秒", init: "3" },
  ],
  dynamodb: [
    NAME,
    { key: "pk", label: "キー", type: "text", init: "id" },
    {
      key: "billing",
      label: "課金",
      type: "select",
      options: ["オンデマンド", "プロビジョンド"],
      init: "オンデマンド",
    },
  ],
  s3: [
    NAME,
    { key: "versioning", label: "バージョン管理", type: "toggle", init: false },
    { key: "block", label: "公開ブロック", type: "toggle", init: true },
  ],
  user: [NAME],
  device: [
    NAME,
    {
      key: "type",
      label: "種類",
      type: "select",
      options: ["ブラウザ", "スマホアプリ", "IoT 機器", "店舗の端末"],
      init: "ブラウザ",
    },
  ],
  external: [NAME, { key: "to", label: "接続先", type: "text", init: "" }],
  note: [],
  cloudfront: [
    NAME,
    { key: "https", label: "HTTPS のみ", type: "toggle", init: true },
    {
      key: "price",
      label: "配信地域",
      type: "select",
      options: ["すべて", "北米・欧州・アジア", "北米・欧州"],
      init: "すべて",
    },
  ],
  apigw: [
    NAME,
    { key: "type", label: "種類", type: "select", options: ["HTTP", "REST"], init: "HTTP" },
    { key: "auth", label: "認証", type: "select", options: ["なし", "IAM", "JWT"], init: "なし" },
  ],
  alb: [
    NAME,
    {
      key: "scheme",
      label: "向き",
      type: "select",
      options: ["インターネット向け", "内部"],
      init: "インターネット向け",
    },
  ],
  ecs: [
    NAME,
    {
      key: "cpu",
      label: "CPU",
      type: "select",
      options: ["0.25 vCPU", "0.5 vCPU", "1 vCPU", "2 vCPU"],
      init: "0.25 vCPU",
    },
    { key: "memory", label: "メモリ", type: "number", unit: "MB", init: "512" },
    { key: "count", label: "台数", type: "number", unit: "台", init: "1" },
  ],
  rds: [
    NAME,
    {
      key: "engine",
      label: "エンジン",
      type: "select",
      options: ["PostgreSQL", "MySQL", "Aurora PostgreSQL", "Aurora MySQL"],
      init: "PostgreSQL",
    },
    { key: "class", label: "サイズ", type: "text", init: "db.t4g.micro" },
    { key: "multiAz", label: "マルチ AZ", type: "toggle", init: false },
  ],
  sqs: [
    NAME,
    { key: "fifo", label: "FIFO", type: "toggle", init: false },
    { key: "visibility", label: "可視性", type: "number", unit: "秒", init: "30" },
  ],
  sns: [NAME, { key: "fifo", label: "FIFO", type: "toggle", init: false }],
  eventbridge: [
    NAME,
    {
      key: "kind",
      label: "種類",
      type: "select",
      options: ["イベント", "スケジュール"],
      init: "イベント",
    },
    // 種類がスケジュールのときだけ使う（rate(…) か cron(…) の形）
    { key: "schedule", label: "間隔", type: "text", init: "rate(1 day)" },
  ],
  route53: [NAME, { key: "domain", label: "ドメイン", type: "text", init: "example.com" }],
  appsync: [
    NAME,
    {
      key: "auth",
      label: "認証",
      type: "select",
      options: ["API キー", "IAM", "Cognito"],
      init: "API キー",
    },
  ],
  waf: [NAME, { key: "managed", label: "標準のルール", type: "toggle", init: true }],
  cognito: [
    NAME,
    {
      key: "signin",
      label: "サインイン",
      type: "select",
      options: ["メールアドレス", "ユーザー名"],
      init: "メールアドレス",
    },
    { key: "mfa", label: "多要素認証", type: "toggle", init: false },
  ],
  stepfunctions: [
    NAME,
    { key: "type", label: "種類", type: "select", options: ["標準", "高速"], init: "標準" },
  ],
  ec2: [
    NAME,
    { key: "class", label: "サイズ", type: "text", init: "t4g.micro" },
    { key: "count", label: "台数", type: "number", unit: "台", init: "1" },
  ],
  apprunner: [
    NAME,
    {
      key: "cpu",
      label: "CPU",
      type: "select",
      options: ["0.25 vCPU", "0.5 vCPU", "1 vCPU", "2 vCPU"],
      init: "0.25 vCPU",
    },
    { key: "memory", label: "メモリ", type: "number", unit: "MB", init: "512" },
  ],
  elasticache: [
    NAME,
    {
      key: "engine",
      label: "エンジン",
      type: "select",
      options: ["Valkey", "Redis OSS", "Memcached"],
      init: "Valkey",
    },
    { key: "class", label: "サイズ", type: "text", init: "cache.t4g.micro" },
  ],
  opensearch: [
    NAME,
    { key: "class", label: "サイズ", type: "text", init: "t3.small.search" },
    { key: "count", label: "台数", type: "number", unit: "台", init: "1" },
  ],
  efs: [NAME, { key: "encrypted", label: "暗号化", type: "toggle", init: true }],
  kinesis: [
    NAME,
    {
      key: "mode",
      label: "容量",
      type: "select",
      options: ["オンデマンド", "プロビジョンド"],
      init: "オンデマンド",
    },
  ],
  firehose: [NAME, { key: "buffer", label: "ためる時間", type: "number", unit: "秒", init: "300" }],
  ses: [NAME, { key: "domain", label: "ドメイン", type: "text", init: "example.com" }],
  secrets: [NAME, { key: "rotate", label: "自動で更新", type: "toggle", init: false }],
  bedrock: [NAME, { key: "model", label: "モデル", type: "text", init: "" }],
  natgw: [NAME],
  vpc: [NAME, { key: "cidr", label: "CIDR", type: "text", init: "10.0.0.0/16" }],
  subnet: [
    NAME,
    { key: "cidr", label: "CIDR", type: "text", init: "10.0.0.0/24" },
    {
      key: "scope",
      label: "種類",
      type: "select",
      options: ["プライベート", "パブリック"],
      init: "プライベート",
    },
  ],
};

export interface PartData extends Record<string, unknown> {
  kind: PartKind;
  /** 詳細の値。 */
  props: Record<string, Value>;
  /** 部品に表示する項目。 */
  show: string[];
  /** 詳細設計：主なリソースに重ねる CloudFormation のプロパティ（CfnFields.tsx）。 */
  cfn?: Record<string, unknown>;
  /** 付随するリソースの詳細設計。キーは、論理 ID から部品の論理 ID を除いた残り（`Role` など）。 */
  cfnParts?: Record<string, Record<string, unknown>>;
  /** 見積もりの、この部品だけの想定の量（`requests`・`stored`・`transfer`・`users`）。 */
  usage?: Record<string, number>;
}

export function initialData(kind: PartKind): PartData {
  return {
    kind,
    props: Object.fromEntries(FIELDS[kind].map((f) => [f.key, f.init])),
    show: [],
  };
}

/** 部品に表示する項目と、その値の書き方。 */
export function shownProps(data: PartData): { key: string; label: string; text: string }[] {
  return FIELDS[data.kind]
    .filter((f) => data.show.includes(f.key))
    .map((f) => {
      const v = data.props[f.key] ?? f.init;
      // 選ぶ項目の値は日本語のまま持っていて、見せるときだけ言葉を変える
      const shown = f.type === "select" ? t(String(v)) : String(v);
      const text =
        typeof v === "boolean"
          ? t(v ? "オン" : "オフ")
          : `${shown}${f.unit ? ` ${t(f.unit)}` : ""}`;
      return { key: f.key, label: t(f.label), text };
    });
}

/** 名前を付けていれば名前を、なければ部品の種類を見出しにする。 */
export function titleOf(data: PartData): { title: string; sub: string } {
  const part = PARTS[data.kind];
  const name = String(data.props.name ?? "").trim();
  return name ? { title: name, sub: t(part.name) } : { title: t(part.name), sub: t(part.sub) };
}

/** 表示する項目の数に合わせた、部品の高さ。 */
export const pieceHeight = (shown: number) => PIECE.h + (shown ? shown * 20 + 13 : 0);
