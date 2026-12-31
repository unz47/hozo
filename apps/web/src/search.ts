// 部品の検索。名前・説明（日本語と英語の両方）と、よく使う別の呼び方で探す。
// 名前の頭に合うものを先に、言葉の途中に合うものをそのあとに並べる。

import { bothOf } from "./i18n";
import { GROUPS, PARTS, type PartKind } from "./parts";

/** 名前や説明に出てこないが、探すときに打ちそうな言葉。カタカナの読みも入れる。 */
const ALIAS: Partial<Record<PartKind, string>> = {
  user: "人 person client クライアント",
  device: "スマホ モバイル mobile iot ブラウザ browser",
  external: "saas 外部 third party api",
  note: "コメント comment text テキスト",
  route53: "ルート53 domain ドメイン",
  cloudfront: "クラウドフロント cdn キャッシュ",
  apigw: "rest http websocket エンドポイント endpoint",
  appsync: "アップシンク api",
  alb: "elb nlb 負荷分散 load balancer",
  lambda: "ラムダ function サーバーレス serverless faas",
  ecs: "fargate ファーゲート docker ドッカー container",
  ec2: "インスタンス instance vm 仮想マシン",
  stepfunctions: "ステップファンクション state machine ステートマシン",
  dynamodb: "ダイナモ db nosql データベース",
  s3: "ストレージ storage オブジェクト object 静的 static",
  rds: "aurora オーロラ mysql postgres postgresql sql db",
  elasticache: "redis レディス memcached valkey",
  opensearch: "elasticsearch エラスティックサーチ 全文検索 search",
  efs: "nfs ストレージ storage",
  sqs: "queue メッセージ message",
  sns: "通知 notification pub sub push プッシュ",
  eventbridge: "イベントブリッジ cron スケジュール schedule バス bus",
  kinesis: "キネシス stream ストリーミング streaming",
  firehose: "ファイアホース データ配信 delivery",
  ses: "email eメール mail",
  waf: "firewall 攻撃 防御",
  cognito: "コグニート ログイン login auth 認可 user pool ユーザープール",
  secrets: "シークレット パスワード password key キー secret",
  bedrock: "ベッドロック llm claude クロード ai 生成 genai",
  vpc: "network 仮想ネットワーク",
  subnet: "サブネット private public プライベート パブリック",
  natgw: "nat internet インターネット",
};

/** 比べる前にそろえる。全角・半角、大文字・小文字、空白と記号の違いを無視する。 */
const norm = (s: string) =>
  s
    .normalize("NFKC")
    .toLowerCase()
    .replace(/[\s\-_・/（）()]/g, "");

const LISTED: PartKind[] = GROUPS.flatMap((g) => g.kinds);

/** 名前・説明・別名を、空白で区切った語ごとにそろえたもの。 */
const tokens = (kind: PartKind) => {
  const p = PARTS[kind];
  return [...bothOf(p.name), ...bothOf(p.sub), ALIAS[kind] ?? ""]
    .flatMap((w) => w.split(/\s+/))
    .filter(Boolean)
    .map(norm);
};

/** 打った言葉に合う部品を、合う度合いの高い順に返す。空なら空の配列。 */
export function findParts(query: string): PartKind[] {
  const q = norm(query);
  if (!q) return [];
  const scored: { kind: PartKind; score: number; at: number }[] = [];
  LISTED.forEach((kind, at) => {
    const p = PARTS[kind];
    // 名前は全体でも、語ごと（Secrets Manager の Manager など）でも合わせる
    const full = bothOf(p.name);
    const names = [...full, ...full.flatMap((n) => n.split(" "))].map(norm);
    const words = [kind, ...bothOf(p.sub), ...(ALIAS[kind] ?? "").split(" ")]
      .filter(Boolean)
      .map(norm);
    let score = 0;
    if (names.some((n) => n === q)) score = 4;
    else if (names.some((n) => n.startsWith(q))) score = 3;
    else if (words.some((w) => w.startsWith(q))) score = 2;
    // 途中に合うかは語ごとに見る（空白を詰めた「loadbalancer」の中の「db」に合わせない）
    else if (tokens(kind).some((w) => w.includes(q))) score = 1;
    if (score) scored.push({ kind, score, at });
  });
  return scored.sort((a, b) => b.score - a.score || a.at - b.at).map((s) => s.kind);
}
