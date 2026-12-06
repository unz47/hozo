// AWS の公開価格表（Price List の一括ファイル）から、月額の見積もりに使う単価表を作る。
//
// 使い方:
//   node scripts/prices.mjs --cache <作業用フォルダ> [--regions ap-northeast-1,us-east-1] [--out <出力>] [--refresh]
//   --cache   取ってきたファイルを置く場所。あれば再利用する（CSV は版ごとに置くので、版が変われば取り直す）
//   --regions 地域（カンマ区切り）。既定は ap-northeast-1,us-east-1
//   --out     出力先。既定は packages/engine/data/prices.json
//   --refresh 目次（index.json・region_index.json）を取り直す
//
// 出典（認証なし）:
//   目次      https://pricing.us-east-1.amazonaws.com/offers/v1.0/aws/index.json
//   地域の目次 …/offers/v1.0/aws/<サービス>/current/region_index.json
//   本体      region_index の currentVersionUrl の index.json を index.csv に替えたもの
//   CloudFront・Route 53 の世界共通の料金は、地域 "aws-other" のファイルにある
//
// 形は packages/engine/data/prices.schema.md のとおり。すべて USD・オンデマンド。
//
// 条件の決め方:
//   - CSV の列（usageType・Product Family など）を実際に見て、サービスごとに 1 行に絞れる条件を決めた（下の RULES）
//   - usageType は地域の接頭辞（APN1- など）を外して比べる。us-east-1 は接頭辞のない行と USE1- の行が混ざる
//   - 段階のある料金は、価格が 0 でない行のうち StartingRange が最小の段を使う（無料枠の 0 の行は使わない）
//   - 同じキーに同じ段で違う値が 2 つ以上あれば「食い違い」として表示する（値は小さいほうを使う）
//   - 見つからないキーは書かない。最後に一覧を表示する
//   - EC2・RDS・ElastiCache・OpenSearch は現行の世代（t3・t4g・m5〜m8・c5〜c8・r5〜r8 系と派生）だけにする

import {
  createReadStream,
  createWriteStream,
  existsSync,
  mkdirSync,
  readFileSync,
  renameSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { Readable } from "node:stream";
import { pipeline } from "node:stream/promises";
import { fileURLToPath } from "node:url";

const BASE = "https://pricing.us-east-1.amazonaws.com";
const HERE = dirname(fileURLToPath(import.meta.url));

// ---- 引数 ----
const argv = process.argv.slice(2);
const opt = (name, def) => {
  const i = argv.indexOf(name);
  return i >= 0 && argv[i + 1] ? argv[i + 1] : def;
};
const CACHE = opt("--cache");
const REGIONS = opt("--regions", "ap-northeast-1,us-east-1")
  .split(",")
  .map((s) => s.trim())
  .filter(Boolean);
const OUT = resolve(opt("--out", join(HERE, "../../../packages/engine/data/prices.json")));
const REFRESH = argv.includes("--refresh");
if (!CACHE) {
  console.error(
    "使い方: node scripts/prices.mjs --cache <作業用フォルダ> [--regions a,b] [--out <出力>] [--refresh]",
  );
  process.exit(1);
}

/** usageType の地域の接頭辞。表にない地域は足す。 */
const USAGE_PREFIX = {
  "us-east-1": "USE1",
  "us-east-2": "USE2",
  "us-west-1": "USW1",
  "us-west-2": "USW2",
  "ca-central-1": "CAN1",
  "sa-east-1": "SAE1",
  "eu-west-1": "EU",
  "eu-west-2": "EUW2",
  "eu-west-3": "EUW3",
  "eu-central-1": "EUC1",
  "eu-north-1": "EUN1",
  "ap-northeast-1": "APN1",
  "ap-northeast-2": "APN2",
  "ap-northeast-3": "APN3",
  "ap-southeast-1": "APS1",
  "ap-southeast-2": "APS2",
  "ap-south-1": "APS3",
};
/** CloudFront の送信料金の地域（その地域の利用者へ配る想定）。 */
const edgeOf = (region) =>
  /^ap-northeast-[13]$/.test(region)
    ? "JP"
    : region.startsWith("us-")
      ? "US"
      : region.startsWith("ca-")
        ? "CA"
        : region.startsWith("eu-")
          ? "EU"
          : region.startsWith("sa-")
            ? "SA"
            : region.startsWith("ap-south-")
              ? "IN"
              : /^ap-southeast-[24]$/.test(region)
                ? "AU"
                : region.startsWith("ap-")
                  ? "AP"
                  : region.startsWith("me-") || region.startsWith("il-")
                    ? "ME"
                    : region.startsWith("af-")
                      ? "ZA"
                      : "US";

for (const r of REGIONS) {
  if (!USAGE_PREFIX[r]) {
    console.error(`地域 ${r} の usageType の接頭辞が表にありません。USAGE_PREFIX に足してください`);
    process.exit(1);
  }
}

// ---- 絞りこみの条件 ----
// 現行の世代（t3・t3a・t4g・m/c/r の 5〜8 世代と派生：m7i-flex、r6gd、c5n など）
const GEN = "(?:t3a?|t4g|[mcr][5-8][a-z-]*)";
const EC2_TYPE = new RegExp(`^${GEN}\\.[a-z0-9]+$`);
const RDS_TYPE = new RegExp(`^db\\.${GEN}\\.[a-z0-9]+$`);
const CACHE_TYPE = new RegExp(`^cache\\.${GEN}\\.[a-z0-9]+$`);
const SEARCH_TYPE = new RegExp(`^${GEN}\\.[a-z0-9]+\\.search$`);
const RDS_ENGINE = {
  PostgreSQL: "postgres",
  MySQL: "mysql",
  "Aurora PostgreSQL": "aurora-postgresql",
  "Aurora MySQL": "aurora-mysql",
};
const CACHE_ENGINE = { Redis: "redis", Valkey: "valkey", Memcached: "memcached" };

/**
 * 規則。u は usageType から地域の接頭辞を外したもの、r は CSV の 1 行（列名 → 値）、c は地域など。
 * unit の test は (u, r, c) の順に受け取る。
 * key が null を返した行は使わない。scale は単価に掛ける数（100 万単位など）。
 */
const unit = (key, test, scale = 1) => ({
  cat: "unit",
  key: (r, u, c) => (test(u, r, c) ? key : null),
  scale,
});

const RULES = {
  AmazonEC2: {
    // 4 億バイトを超えるので、行を分ける前に文字列で粗く落とす
    pre: (line) =>
      line.includes("BoxUsage:") ||
      line.includes("NatGateway-") ||
      line.includes("EBS:VolumeUsage.gp3"),
    rules: [
      {
        cat: "ec2",
        // Linux・Shared・ライセンス込みでない・追加ソフトなし・Used・オンデマンド
        key: (r, u) =>
          (r["Product Family"] === "Compute Instance" ||
            r["Product Family"] === "Compute Instance (bare metal)") &&
          r.Tenancy === "Shared" &&
          r["Operating System"] === "Linux" &&
          r["License Model"] === "No License required" &&
          r["Pre Installed S/W"] === "NA" &&
          r.CapacityStatus === "Used" &&
          r.MarketOption === "OnDemand" &&
          r.operation === "RunInstances" &&
          u === `BoxUsage:${r["Instance Type"]}` &&
          EC2_TYPE.test(r["Instance Type"])
            ? r["Instance Type"]
            : null,
      },
      unit("natHour", (u) => u === "NatGateway-Hours"),
      unit("natGb", (u) => u === "NatGateway-Bytes"),
      unit("ebsGp3GbMonth", (u) => u === "EBS:VolumeUsage.gp3"), // EC2 のディスク（gp3）、GB・月
    ],
  },
  AmazonVPC: { rules: [unit("ipv4Hour", (u) => u === "PublicIPv4:InUseAddress")] },
  AWSELB: {
    rules: [
      unit(
        "albHour",
        (u, r) => r["Product Family"] === "Load Balancer-Application" && u === "LoadBalancerUsage",
      ),
      unit(
        "albLcuHour",
        (u, r) => r["Product Family"] === "Load Balancer-Application" && u === "LCUUsage",
      ),
    ],
  },
  AmazonECS: {
    rules: [
      unit("fargateVcpuHour", (u) => u === "Fargate-vCPU-Hours:perCPU"), // Linux/x86（ARM・Windows は別の usageType）
      unit("fargateGbHour", (u) => u === "Fargate-GB-Hours"),
    ],
  },
  AWSLambda: {
    rules: [
      unit("lambdaRequestM", (u) => u === "Request", 1e6),
      unit("lambdaGbSecond", (u) => u === "Lambda-GB-Second"), // x86。ARM は Lambda-GB-Second-ARM
    ],
  },
  AmazonDynamoDB: {
    rules: [
      unit("dynamoWriteM", (u) => u === "WriteRequestUnits", 1e6),
      unit("dynamoReadM", (u) => u === "ReadRequestUnits", 1e6),
      unit("dynamoGbMonth", (u) => u === "TimedStorage-ByteHrs"), // Standard。最初の 25GB の 0 の段は飛ばす
    ],
  },
  AmazonS3: {
    rules: [
      unit("s3GbMonth", (u) => u === "TimedStorage-ByteHrs"), // Standard の最初の 50TB
      unit("s3Put1k", (u) => u === "Requests-Tier1", 1e3), // PUT・COPY・POST・LIST
      unit("s3Get1k", (u) => u === "Requests-Tier2", 1e3), // GET など
    ],
  },
  AWSQueueService: {
    rules: [
      // 標準キュー。us-east-1 だけ名前が Requests-RBP・Requests-FIFO-RBP になっている
      unit("sqsM", (u) => u === "Requests-Tier1" || u === "Requests-RBP", 1e6),
      unit("sqsFifoM", (u) => u === "Requests-FIFO-Tier1" || u === "Requests-FIFO-RBP", 1e6),
    ],
  },
  AmazonSNS: { rules: [unit("snsM", (u) => u === "Requests-Tier1", 1e6)] }, // 標準トピックの発行
  AmazonApiGateway: { rules: [unit("httpApiM", (u) => u === "ApiGatewayHttpRequest", 1e6)] },
  AmazonKinesis: {
    rules: [
      unit("kinesisStreamHour", (u) => u === "OnDemand-StreamHour"),
      unit("kinesisGbIn", (u) => u === "OnDemand-BilledIncomingBytes"),
      unit("kinesisShardHour", (u) => u === "Storage-ShardHour"),
    ],
  },
  AmazonKinesisFirehose: { rules: [unit("firehoseGb", (u) => u === "BilledBytes")] }, // Direct PUT の取り込み
  AmazonCloudFront: {
    global: true,
    rules: [
      unit("cloudfrontGb", (_u, r, c) => r.usageType === `${c.edge}-DataTransfer-Out-Bytes`),
      unit("cloudfront10k", (_u, r, c) => r.usageType === `${c.edge}-Requests-Tier2-HTTPS`, 1e4),
    ],
  },
  AmazonRoute53: {
    global: true,
    rules: [
      unit("route53Zone", (_u, r) => r.usageType === "HostedZone"), // 最初の 25 ゾーン
      unit("route53QueryM", (_u, r) => r.usageType === "DNS-Queries", 1e6), // 標準のクエリ
    ],
  },
  awswaf: {
    rules: [
      unit("wafAcl", (u) => u === "WebACLV2"),
      unit("wafRule", (u) => u === "RuleV2"),
      unit("wafM", (u) => u === "RequestV2-Tier1", 1e6), // 既定の WCU（1500）まで
    ],
  },
  AWSSecretsManager: {
    rules: [
      unit("secretMonth", (u) => u === "AWSSecretsManager-Secrets"),
      unit("secret10k", (u) => u === "AWSSecretsManagerAPIRequest", 1e4),
    ],
  },
  AmazonStates: {
    rules: [
      unit("sfnTransition1k", (u) => u === "StateTransition", 1e3), // Standard
      unit("sfnExpressM", (u) => u === "StepFunctions-Request", 1e6), // Express のリクエスト（時間の分は含まない）
    ],
  },
  AWSAppSync: { rules: [unit("appsyncM", (u) => u === "GraphQLInvocation", 1e6)] },
  AmazonSES: {
    rules: [
      unit("ses1k", (u, r) => r["Product Family"] === "Sending Email" && u === "Recipients", 1e3),
    ],
  },
  AmazonEFS: { rules: [unit("efsGbMonth", (u) => u === "TimedStorage-ByteHrs")] }, // Standard（リージョン）
  AWSEvents: {
    rules: [
      unit("eventsM", (u, r) => u === "Event-64K-Chunks" && r.operation === "PutEvents", 1e6),
    ],
  },
  AmazonRDS: {
    rules: [
      {
        cat: "rds",
        key: (r, u) => {
          if (
            r["Product Family"] !== "Database Instance" ||
            r["License Model"] !== "No license required"
          )
            return null;
          const engine = RDS_ENGINE[r["Database Engine"]];
          const type = r["Instance Type"];
          if (!engine || !RDS_TYPE.test(type)) return null;
          if (engine.startsWith("aurora")) {
            // Aurora Standard（I/O は別に auroraIoM で数える）。I/O-Optimized は使わない
            return r["Deployment Option"] === "Single-AZ" && u === `InstanceUsage:${type}`
              ? `${engine}|${type}`
              : null;
          }
          if (r["Deployment Option"] === "Single-AZ" && u === `InstanceUsage:${type}`)
            return `${engine}|single|${type}`;
          if (r["Deployment Option"] === "Multi-AZ" && u === `Multi-AZUsage:${type}`)
            return `${engine}|multi|${type}`;
          return null;
        },
      },
      unit("rdsGp3GbMonth", (u) => u === "RDS:GP3-Storage"), // Single-AZ
      unit("auroraGbMonth", (u) => u === "Aurora:StorageUsage"), // Aurora Standard
      unit("auroraIoM", (u) => u === "Aurora:StorageIOUsage", 1e6),
    ],
  },
  AmazonElastiCache: {
    rules: [
      {
        cat: "elasticache",
        key: (r, u) => {
          const engine = CACHE_ENGINE[r["Cache Engine"]];
          const type = r["Instance Type"];
          return r["Product Family"] === "Cache Instance" &&
            engine &&
            CACHE_TYPE.test(type) &&
            u === `NodeUsage:${type}`
            ? `${engine}|${type}`
            : null;
        },
      },
    ],
  },
  AmazonES: {
    rules: [
      {
        cat: "opensearch",
        key: (r, u) => {
          const type = r["Instance Type"];
          return r["Product Family"] === "Amazon OpenSearch Service Instance" &&
            SEARCH_TYPE.test(type) &&
            u === `ESInstance:${type.replace(/\.search$/, "")}`
            ? type
            : null;
        },
      },
      unit("opensearchGp3GbMonth", (u) => u === "ES:GP3-Storage"),
    ],
  },
  AmazonCognito: { rules: [unit("cognitoMau", (u) => u === "CognitoEssentialsMAU")] }, // Essentials（無料枠の行は別）
};

/** スキーマにある unit のキー。見つからなかったものを最後に表示するのに使う。 */
const UNIT_KEYS = [
  "natHour",
  "natGb",
  "ipv4Hour",
  "albHour",
  "albLcuHour",
  "fargateVcpuHour",
  "fargateGbHour",
  "lambdaRequestM",
  "lambdaGbSecond",
  "dynamoWriteM",
  "dynamoReadM",
  "dynamoGbMonth",
  "s3GbMonth",
  "s3Put1k",
  "s3Get1k",
  "sqsM",
  "sqsFifoM",
  "snsM",
  "httpApiM",
  "kinesisStreamHour",
  "kinesisGbIn",
  "kinesisShardHour",
  "firehoseGb",
  "cloudfrontGb",
  "cloudfront10k",
  "route53Zone",
  "route53QueryM",
  "wafAcl",
  "wafRule",
  "wafM",
  "secretMonth",
  "secret10k",
  "sfnTransition1k",
  "sfnExpressM",
  "appsyncM",
  "ses1k",
  "efsGbMonth",
  "eventsM",
  "rdsGp3GbMonth",
  "ebsGp3GbMonth",
  "auroraGbMonth",
  "auroraIoM",
  "opensearchGp3GbMonth",
  "cognitoMau",
];
const MAP_CATS = ["ec2", "rds", "elasticache", "opensearch"];

// ---- 取得 ----
async function download(url, file) {
  mkdirSync(dirname(file), { recursive: true });
  const res = await fetch(url);
  if (!res.ok) throw new Error(`${res.status} ${url}`);
  await pipeline(Readable.fromWeb(res.body), createWriteStream(`${file}.part`));
  renameSync(`${file}.part`, file);
}
async function cachedJson(url, file) {
  if (REFRESH || !existsSync(file)) await download(url, file);
  return JSON.parse(readFileSync(file, "utf8"));
}
async function cachedFile(url, file) {
  if (!existsSync(file)) {
    console.log(`取得 ${url}`);
    await download(url, file);
  }
  return file;
}

// ---- CSV ----
function parseCsvLine(line) {
  const out = [];
  let cur = "";
  let quoted = false;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (quoted) {
      if (ch === '"') {
        if (line[i + 1] === '"') {
          cur += '"';
          i++;
        } else quoted = false;
      } else cur += ch;
    } else if (ch === '"') quoted = true;
    else if (ch === ",") {
      out.push(cur);
      cur = "";
    } else cur += ch;
  }
  out.push(cur);
  return out;
}

/** CSV を流しながら読む。先頭のメタ情報（"Publication Date" など）を返し、各行を onRow に渡す。 */
async function readPriceCsv(file, pre, onRow) {
  const meta = {};
  let header = null;
  let pending = "";
  const rl = createInterface({ input: createReadStream(file), crlfDelay: Infinity });
  for await (const raw of rl) {
    // 引用符の中の改行に備えて、引用符の数が奇数なら次の行とつなぐ
    const line = pending ? `${pending}\n${raw}` : raw;
    if ((line.match(/"/g)?.length ?? 0) % 2 === 1) {
      pending = line;
      continue;
    }
    pending = "";
    if (!header) {
      const v = parseCsvLine(line);
      if (v[0] === "SKU") header = v;
      else meta[v[0]] = v[1];
      continue;
    }
    if (pre && !pre(line)) continue;
    const v = parseCsvLine(line);
    const r = {};
    for (let i = 0; i < header.length; i++) r[header[i]] = v[i] ?? "";
    onRow(r);
  }
  return meta;
}

// ---- 本体 ----
mkdirSync(CACHE, { recursive: true });
const index = await cachedJson(`${BASE}/offers/v1.0/aws/index.json`, join(CACHE, "index.json"));

// どのファイルが要るか（地域ごと＋世界共通の aws-other）
const jobs = [];
for (const [offer, spec] of Object.entries(RULES)) {
  const entry = index.offers[offer];
  if (!entry) {
    console.warn(`目次に ${offer} がありません`);
    continue;
  }
  const ri = await cachedJson(
    BASE + entry.currentRegionIndexUrl,
    join(CACHE, offer, "region_index.json"),
  );
  const fileRegions = spec.global ? ["aws-other"] : REGIONS;
  for (const fr of fileRegions) {
    const reg = ri.regions[fr];
    if (!reg) {
      console.warn(`${offer} に地域 ${fr} のファイルがありません`);
      continue;
    }
    const version = reg.currentVersionUrl.split("/").at(-3);
    const url = BASE + reg.currentVersionUrl.replace(/index\.json$/, "index.csv");
    jobs.push({ offer, spec, fileRegion: fr, url, file: join(CACHE, offer, version, `${fr}.csv`) });
  }
}
await Promise.all(jobs.map((j) => cachedFile(j.url, j.file)));

/** 候補：region → cat → key → [{ start, price }] */
const cand = Object.fromEntries(
  REGIONS.map((r) => [r, Object.fromEntries(["unit", ...MAP_CATS].map((c) => [c, new Map()]))]),
);
const versions = {};
const prefixSeen = Object.fromEntries(REGIONS.map((r) => [r, 0]));
const started = Date.now();

for (const job of jobs) {
  // 世界共通のファイルは、すべての地域に同じ規則を当てる（CloudFront は地域ごとに送信先の地域が違う）
  const targets = job.fileRegion === "aws-other" ? REGIONS : [job.fileRegion];
  const ctxs = targets.map((region) => ({
    region,
    prefix: `${USAGE_PREFIX[region]}-`,
    edge: edgeOf(region),
  }));
  const meta = await readPriceCsv(job.file, job.spec.pre, (r) => {
    if (r.TermType !== "OnDemand" || r.Currency !== "USD") return;
    const price = Number(r.PricePerUnit);
    if (!(price > 0)) return; // 無料枠などの 0 の行は使わない
    for (const c of ctxs) {
      if (job.fileRegion !== "aws-other" && r["Region Code"] !== c.region) continue;
      const u = r.usageType.startsWith(c.prefix) ? r.usageType.slice(c.prefix.length) : r.usageType;
      if (u !== r.usageType) prefixSeen[c.region]++;
      for (const rule of job.spec.rules) {
        const key = rule.key(r, u, c);
        if (!key) continue;
        const m = cand[c.region][rule.cat];
        if (!m.has(key)) m.set(key, []);
        m.get(key).push({
          start: Number(r.StartingRange || 0),
          price: price * (rule.scale ?? 1),
          usage: r.usageType,
        });
      }
    }
  });
  const pub = (meta["Publication Date"] ?? "").slice(0, 10);
  if (pub && (!versions[job.offer] || pub > versions[job.offer])) versions[job.offer] = pub;
}

for (const region of REGIONS) {
  if (!prefixSeen[region])
    console.warn(
      `注意: ${region} の行に接頭辞 ${USAGE_PREFIX[region]}- が 1 つもありません。表を確かめてください`,
    );
}

// 候補から 1 つに決める：0 でない最初の段。同じ段で値が違えば食い違いとして表示する
const round = (x) => Number(x.toPrecision(10));
const conflicts = [];
const regionsOut = {};
for (const region of REGIONS) {
  const out = {};
  for (const cat of ["ec2", "rds", "elasticache", "opensearch", "unit"]) {
    const entries = [...cand[region][cat]].sort(([a], [b]) =>
      a.localeCompare(b, "en", { numeric: true }),
    );
    const obj = {};
    for (const [key, list] of entries) {
      const start = Math.min(...list.map((x) => x.start));
      const first = list.filter((x) => x.start === start);
      const prices = [...new Set(first.map((x) => round(x.price)))];
      if (prices.length > 1)
        conflicts.push(
          `${region} ${cat} ${key}: ${prices.join(" / ")}（${[...new Set(first.map((x) => x.usage))].join(", ")}）`,
        );
      obj[key] = Math.min(...prices);
    }
    if (cat === "unit") {
      out.unit = Object.fromEntries(UNIT_KEYS.filter((k) => k in obj).map((k) => [k, obj[k]]));
    } else out[cat] = obj;
  }
  regionsOut[region] = out;
}

const date = Object.values(versions).sort().at(-1) ?? index.publicationDate.slice(0, 10);
const result = {
  date,
  versions: Object.fromEntries(Object.entries(versions).sort()),
  regions: regionsOut,
};

// 小さく保つため、地域の下の各分類は 1 行 1 キーにして、ほかは詰める
const json = `{\n  "date": ${JSON.stringify(result.date)},\n  "versions": ${JSON.stringify(result.versions)},\n  "regions": {\n${REGIONS.map(
  (region) =>
    `    ${JSON.stringify(region)}: {\n${Object.entries(regionsOut[region])
      .map(([cat, obj]) => {
        const lines = Object.entries(obj).map(([k, v]) => `        ${JSON.stringify(k)}: ${v}`);
        return `      ${JSON.stringify(cat)}: {\n${lines.join(",\n")}\n      }`;
      })
      .join(",\n")}\n    }`,
).join(",\n")}\n  }\n}\n`;
JSON.parse(json); // 形が壊れていないか確かめる
mkdirSync(dirname(OUT), { recursive: true });
writeFileSync(OUT, json);

// ---- 報告 ----
console.log(
  `\n書き出し: ${OUT}（${(statSync(OUT).size / 1024).toFixed(1)} KB、読み込み ${((Date.now() - started) / 1000).toFixed(1)} 秒）`,
);
console.log(`date: ${date}`);
for (const region of REGIONS) {
  const o = regionsOut[region];
  const counts = Object.entries(o)
    .map(([cat, obj]) => `${cat} ${Object.keys(obj).length}`)
    .join("、");
  console.log(`${region}: ${counts}`);
}
let missingAny = false;
for (const region of REGIONS) {
  const o = regionsOut[region];
  const missing = [
    ...UNIT_KEYS.filter((k) => !(k in o.unit)).map((k) => `unit.${k}`),
    ...MAP_CATS.filter((c) => Object.keys(o[c]).length === 0).map((c) => `${c}（1 つもない）`),
  ];
  if (missing.length) {
    missingAny = true;
    console.log(`見つからなかったキー（${region}）: ${missing.join(", ")}`);
  }
}
if (!missingAny) console.log("見つからなかったキー: なし");
if (conflicts.length) {
  console.log(`食い違い（小さいほうを使った）: ${conflicts.length} 件`);
  for (const c of conflicts.slice(0, 30)) console.log(`  ${c}`);
}
