//! 月額のおおよその見積もり。
//!
//! 単価は AWS の公開価格表から作った `data/prices.json`（`apps/web/scripts/prices.mjs`）。オンデマンド、無料枠は引かない。
//! 部品の設定（サイズ、台数、メモリなど）と、使われ方の想定（少・中・多）から、部品ごとの月額を出す。
//!
//! - 「固定」：置いておくだけで毎時かかる（EC2、RDS、NAT ゲートウェイ、ロードバランサーなど）。想定によらない
//! - 「使った分」：リクエストや容量で決まる。想定の量で計算した目安
//!
//! 単価が見つからない部品は、金額を出さずに「不明」とする（推測で埋めない）。

use crate::model::{Graph, Node};
use serde::Serialize;
use serde_json::Value;

const PRICES: &str = include_str!("../data/prices.json");
/// 1 か月の時間（AWS の料金ページと同じ 730 時間）。
const HOURS: f64 = 730.0;

#[derive(Serialize, Debug, Default)]
pub struct Estimate {
    pub region: String,
    /// 価格表の版の日付。
    pub date: String,
    /// 想定の量（`small`・`medium`・`large`）。
    pub level: String,
    /// 金額が分かった部品の合計（USD／月）。
    pub total: f64,
    /// そのうち固定のぶん。
    pub fixed: f64,
    pub items: Vec<Item>,
    /// 金額を出せなかった部品の数。
    pub unknown: usize,
}

#[derive(Serialize, Debug)]
pub struct Item {
    pub id: String,
    pub title: String,
    /// USD／月。分からないときは `None`。
    pub monthly: Option<f64>,
    /// 置いておくだけでかかるか。
    pub fixed: bool,
    /// 計算の内訳（人が読む 1 行）。
    pub detail: String,
    /// 計算に使った想定の量（`requests`・`stored`・`transfer`・`users` → 値）。部品ごとに変えられる。
    pub usage: std::collections::BTreeMap<&'static str, f64>,
}

/// 使われ方の想定。どの量を計算に使ったかを覚えておく（画面で、部品ごとに変える欄を出すため）。
#[derive(Default)]
struct Load {
    /// 月のリクエスト数
    requests: f64,
    /// ためておくデータ（GB）
    stored: f64,
    /// 外へ送るデータ（GB／月）
    transfer: f64,
    /// 月の利用者数
    users: f64,
    used: std::cell::Cell<u8>,
}

/// 部品ごとに変えられる、想定の量の名前。
const USAGE: [&str; 4] = ["requests", "stored", "transfer", "users"];

impl Load {
    fn take(&self, i: usize, v: f64) -> f64 {
        self.used.set(self.used.get() | (1 << i));
        v
    }
    fn requests(&self) -> f64 {
        self.take(0, self.requests)
    }
    fn stored(&self) -> f64 {
        self.take(1, self.stored)
    }
    fn transfer(&self) -> f64 {
        self.take(2, self.transfer)
    }
    fn users(&self) -> f64 {
        self.take(3, self.users)
    }
    /// 部品の `usage`（`{"requests": 5000000}` など）で上書きした想定。
    fn for_node(&self, n: &Node) -> Load {
        let mut v = [self.requests, self.stored, self.transfer, self.users];
        if let Some(Value::Object(usage)) = n.props.get("usage") {
            for (i, key) in USAGE.iter().enumerate() {
                let x = usage.get(*key).and_then(|x| {
                    x.as_f64()
                        .or_else(|| x.as_str().and_then(|t| t.trim().parse().ok()))
                });
                if let Some(x) = x.filter(|x| x.is_finite() && *x >= 0.0) {
                    v[i] = x;
                }
            }
        }
        Load {
            requests: v[0],
            stored: v[1],
            transfer: v[2],
            users: v[3],
            used: Default::default(),
        }
    }
    /// 計算に使った量と、その値。
    fn used(&self) -> Vec<(&'static str, f64)> {
        let v = [self.requests, self.stored, self.transfer, self.users];
        (0..4)
            .filter(|i| self.used.get() & (1 << i) != 0)
            .map(|i| (USAGE[i], v[i]))
            .collect()
    }
}

fn load(level: &str) -> Load {
    match level {
        "small" => Load {
            requests: 100_000.0,
            stored: 1.0,
            transfer: 5.0,
            users: 1_000.0,
            ..Default::default()
        },
        "large" => Load {
            requests: 10_000_000.0,
            stored: 100.0,
            transfer: 500.0,
            users: 100_000.0,
            ..Default::default()
        },
        _ => Load {
            requests: 1_000_000.0,
            stored: 10.0,
            transfer: 50.0,
            users: 10_000.0,
            ..Default::default()
        },
    }
}

struct Table<'a> {
    region: &'a Value,
}

impl Table<'_> {
    fn unit(&self, key: &str) -> Option<f64> {
        self.region.get("unit")?.get(key)?.as_f64()
    }
    fn of(&self, group: &str, key: &str) -> Option<f64> {
        self.region.get(group)?.get(key)?.as_f64()
    }
}

/// 金額の計算と、その内訳の文。
struct Calc {
    amount: Option<f64>,
    fixed: bool,
    ja: String,
    en: String,
}

fn calc(amount: Option<f64>, fixed: bool, ja: impl Into<String>, en: impl Into<String>) -> Calc {
    Calc {
        amount,
        fixed,
        ja: ja.into(),
        en: en.into(),
    }
}

/// 足し算。どれか 1 つでも単価が分からなければ、全体も分からない。
fn sum(parts: &[Option<f64>]) -> Option<f64> {
    parts.iter().copied().sum()
}

fn count(n: &Node) -> f64 {
    n.number("count", 1, 0, 100) as f64
}

/// 「0.25 vCPU」→ 0.25
fn vcpu(n: &Node) -> f64 {
    n.text("cpu")
        .and_then(|c| c.split_whitespace().next())
        .and_then(|c| c.parse().ok())
        .unwrap_or(0.25)
}

/// EC2 のディスクの大きさ（GB）。詳細設計の `BlockDeviceMappings` に書いてあればその合計、
/// なければ Amazon Linux 2023 のイメージの標準（8 GB）。
fn disk_gb(n: &Node) -> f64 {
    let written: f64 = n
        .props
        .get("cfn")
        .and_then(|c| c.get("BlockDeviceMappings"))
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|m| m.get("Ebs")?.get("VolumeSize"))
                .filter_map(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()))
                .sum()
        })
        .unwrap_or(0.0);
    if written > 0.0 { written } else { 8.0 }
}

fn public_subnet(g: &Graph, n: &Node) -> bool {
    n.parent
        .as_deref()
        .and_then(|p| g.nodes.iter().find(|m| m.id == p))
        .is_some_and(|p| p.kind == "subnet" && p.text("scope") == Some("パブリック"))
}

fn rds_engine(n: &Node) -> &'static str {
    match n.text("engine") {
        Some("MySQL") => "mysql",
        Some("Aurora PostgreSQL") => "aurora-postgresql",
        Some("Aurora MySQL") => "aurora-mysql",
        _ => "postgres",
    }
}

fn one(g: &Graph, n: &Node, t: &Table, l: &Load) -> Option<Calc> {
    let u = |k: &str| t.unit(k);
    let m = |x: f64| x / 1_000_000.0;
    Some(match n.kind.as_str() {
        "lambda" => {
            // 1 回 200 ミリ秒で動く想定
            let gb = n.number("memory", 128, 128, 10240) as f64 / 1024.0;
            let seconds = l.requests() * 0.2 * gb;
            calc(
                sum(&[
                    u("lambdaRequestM").map(|p| p * m(l.requests())),
                    u("lambdaGbSecond").map(|p| p * seconds),
                ]),
                false,
                format!("{}回 × 200 ミリ秒（{gb} GB）", fmt_count(l.requests())),
                format!("{} calls × 200 ms ({gb} GB)", fmt_count(l.requests())),
            )
        }
        "ecs" => {
            let (cpu, mem) = (
                vcpu(n),
                n.number("memory", 512, 512, 122880) as f64 / 1024.0,
            );
            let tasks = count(n);
            calc(
                sum(&[
                    u("fargateVcpuHour").map(|p| p * cpu * HOURS * tasks),
                    u("fargateGbHour").map(|p| p * mem * HOURS * tasks),
                ]),
                true,
                format!("Fargate {cpu} vCPU・{mem} GB × {tasks} 台 × 730 時間"),
                format!("Fargate {cpu} vCPU, {mem} GB × {tasks} tasks × 730 h"),
            )
        }
        "ec2" => {
            let class = n.text("class").unwrap_or("t4g.micro");
            let k = count(n);
            let disk = disk_gb(n);
            calc(
                sum(&[
                    t.of("ec2", class).map(|p| p * HOURS * k),
                    u("ebsGp3GbMonth").map(|p| p * disk * k),
                ]),
                true,
                format!("{class} × {k} 台 × 730 時間 ＋ ディスク {disk} GB（gp3）"),
                format!("{class} × {k} × 730 h + {disk} GB disk (gp3)"),
            )
        }
        "rds" => {
            let engine = rds_engine(n);
            let class = n.text("class").unwrap_or("db.t4g.micro");
            let multi = n.flag("multiAz", false);
            if engine.starts_with("aurora") {
                // Aurora：インスタンス（マルチ AZ なら 2 台）＋ストレージ
                let k = if multi { 2.0 } else { 1.0 };
                let class = if class.starts_with("db.t")
                    && !class.ends_with("medium")
                    && !class.ends_with("large")
                {
                    "db.t4g.medium"
                } else {
                    class
                };
                calc(
                    sum(&[
                        t.of("rds", &format!("{engine}|{class}"))
                            .map(|p| p * HOURS * k),
                        u("auroraGbMonth").map(|p| p * l.stored()),
                    ]),
                    true,
                    format!("{class} × {k} 台 × 730 時間 ＋ {} GB", l.stored()),
                    format!("{class} × {k} × 730 h + {} GB", l.stored()),
                )
            } else {
                let az = if multi { "multi" } else { "single" };
                calc(
                    sum(&[
                        t.of("rds", &format!("{engine}|{az}|{class}"))
                            .map(|p| p * HOURS),
                        u("rdsGp3GbMonth").map(|p| p * 20.0),
                    ]),
                    true,
                    format!(
                        "{class}（{}）× 730 時間 ＋ 20 GB",
                        if multi {
                            "マルチ AZ"
                        } else {
                            "シングル AZ"
                        }
                    ),
                    format!(
                        "{class} ({}) × 730 h + 20 GB",
                        if multi { "Multi-AZ" } else { "Single-AZ" }
                    ),
                )
            }
        }
        "elasticache" => {
            let engine = match n.text("engine") {
                Some("Memcached") => "memcached",
                Some("Redis OSS") => "redis",
                _ => "valkey",
            };
            let class = n.text("class").unwrap_or("cache.t4g.micro");
            calc(
                t.of("elasticache", &format!("{engine}|{class}"))
                    .map(|p| p * HOURS),
                true,
                format!("{class} × 730 時間"),
                format!("{class} × 730 h"),
            )
        }
        "opensearch" => {
            let class = n.text("class").unwrap_or("t3.small.search");
            let k = count(n);
            calc(
                sum(&[
                    t.of("opensearch", class).map(|p| p * HOURS * k),
                    u("opensearchGp3GbMonth").map(|p| p * 10.0 * k),
                ]),
                true,
                format!("{class} × {k} 台 × 730 時間 ＋ 10 GB"),
                format!("{class} × {k} × 730 h + 10 GB"),
            )
        }
        "alb" => {
            // 公開 IPv4 は、インターネット向けなら 2 つのゾーンぶん
            let ips = if n.text("scheme") == Some("内部") {
                0.0
            } else {
                2.0
            };
            calc(
                sum(&[
                    u("albHour").map(|p| p * HOURS),
                    u("albLcuHour").map(|p| p * HOURS),
                    u("ipv4Hour").map(|p| p * HOURS * ips),
                ]),
                true,
                format!("730 時間 ＋ 1 LCU ＋ 公開 IPv4 {ips} つ"),
                format!("730 h + 1 LCU + {ips} public IPv4"),
            )
        }
        "natgw" => calc(
            sum(&[
                u("natHour").map(|p| p * HOURS),
                u("natGb").map(|p| p * l.transfer()),
                u("ipv4Hour").map(|p| p * HOURS),
            ]),
            true,
            format!("730 時間 ＋ {} GB の処理 ＋ 公開 IPv4", l.transfer()),
            format!("730 h + {} GB processed + public IPv4", l.transfer()),
        ),
        "dynamodb" => {
            let (reads, writes) = (l.requests(), l.requests() / 4.0);
            calc(
                sum(&[
                    u("dynamoReadM").map(|p| p * m(reads)),
                    u("dynamoWriteM").map(|p| p * m(writes)),
                    u("dynamoGbMonth").map(|p| p * l.stored()),
                ]),
                false,
                format!(
                    "読む {}回・書く {}回 ＋ {} GB",
                    fmt_count(reads),
                    fmt_count(writes),
                    l.stored()
                ),
                format!(
                    "{} reads, {} writes + {} GB",
                    fmt_count(reads),
                    fmt_count(writes),
                    l.stored()
                ),
            )
        }
        "s3" => calc(
            sum(&[
                u("s3GbMonth").map(|p| p * l.stored()),
                u("s3Get1k").map(|p| p * l.requests() / 1000.0),
                u("s3Put1k").map(|p| p * l.requests() / 10.0 / 1000.0),
            ]),
            false,
            format!("{} GB ＋ 読む {}回", l.stored(), fmt_count(l.requests())),
            format!("{} GB + {} reads", l.stored(), fmt_count(l.requests())),
        ),
        "efs" => calc(
            u("efsGbMonth").map(|p| p * l.stored()),
            false,
            format!("{} GB", l.stored()),
            format!("{} GB", l.stored()),
        ),
        "sqs" => {
            let key = if n.flag("fifo", false) {
                "sqsFifoM"
            } else {
                "sqsM"
            };
            calc(
                u(key).map(|p| p * m(l.requests() * 3.0)),
                false,
                format!("{}件（送る・受ける・消す）", fmt_count(l.requests())),
                format!(
                    "{} messages (send, receive, delete)",
                    fmt_count(l.requests())
                ),
            )
        }
        "sns" => per_request(u("snsM"), l.requests(), "回の発行", "publishes"),
        "eventbridge" if n.text("kind") == Some("スケジュール") => calc(
            Some(0.0),
            false,
            "スケジュールのルールは無料",
            "Scheduled rules are free",
        ),
        "eventbridge" => per_request(u("eventsM"), l.requests(), "件のイベント", "events"),
        "apigw" => per_request(u("httpApiM"), l.requests(), "回の呼び出し", "requests"),
        "appsync" => per_request(u("appsyncM"), l.requests(), "回の操作", "operations"),
        "stepfunctions" => {
            let runs = l.requests() / 10.0;
            if n.text("type") == Some("高速") {
                per_request(u("sfnExpressM"), runs, "回の実行", "executions")
            } else {
                calc(
                    u("sfnTransition1k").map(|p| p * runs * 5.0 / 1000.0),
                    false,
                    format!("{}回の実行 × 5 ステップ", fmt_count(runs)),
                    format!("{} executions × 5 steps", fmt_count(runs)),
                )
            }
        }
        "kinesis" => {
            let provisioned = n.text("mode") == Some("プロビジョンド");
            if provisioned {
                calc(
                    u("kinesisShardHour").map(|p| p * HOURS),
                    true,
                    "1 シャード × 730 時間",
                    "1 shard × 730 h",
                )
            } else {
                calc(
                    sum(&[
                        u("kinesisStreamHour").map(|p| p * HOURS),
                        u("kinesisGbIn").map(|p| p * l.transfer()),
                    ]),
                    true,
                    format!("730 時間 ＋ {} GB の書きこみ", l.transfer()),
                    format!("730 h + {} GB written", l.transfer()),
                )
            }
        }
        "firehose" => calc(
            u("firehoseGb").map(|p| p * l.transfer()),
            false,
            format!("{} GB", l.transfer()),
            format!("{} GB", l.transfer()),
        ),
        "cloudfront" => calc(
            sum(&[
                u("cloudfrontGb").map(|p| p * l.transfer()),
                u("cloudfront10k").map(|p| p * l.requests() / 10_000.0),
            ]),
            false,
            format!(
                "{} GB の配信 ＋ {}回",
                l.transfer(),
                fmt_count(l.requests())
            ),
            format!(
                "{} GB out + {} requests",
                l.transfer(),
                fmt_count(l.requests())
            ),
        ),
        "route53" => calc(
            sum(&[
                u("route53Zone"),
                u("route53QueryM").map(|p| p * m(l.requests())),
            ]),
            true,
            format!("ゾーン 1 つ ＋ {}回の問い合わせ", fmt_count(l.requests())),
            format!("1 zone + {} queries", fmt_count(l.requests())),
        ),
        "waf" => {
            let rules = if n.flag("managed", true) { 3.0 } else { 0.0 };
            calc(
                sum(&[
                    u("wafAcl"),
                    u("wafRule").map(|p| p * rules),
                    u("wafM").map(|p| p * m(l.requests())),
                ]),
                true,
                format!(
                    "ACL 1 つ ＋ ルール {rules} つ ＋ {}回",
                    fmt_count(l.requests())
                ),
                format!(
                    "1 ACL + {rules} rules + {} requests",
                    fmt_count(l.requests())
                ),
            )
        }
        "secrets" => calc(
            sum(&[
                u("secretMonth"),
                u("secret10k").map(|p| p * l.requests() / 100.0 / 10_000.0),
            ]),
            true,
            "秘密の値 1 つ",
            "1 secret",
        ),
        "ses" => {
            let mails = l.requests() / 10.0;
            calc(
                u("ses1k").map(|p| p * mails / 1000.0),
                false,
                format!("{}通", fmt_count(mails)),
                format!("{} emails", fmt_count(mails)),
            )
        }
        "cognito" => {
            // 月 1 万人までは無料枠（Essentials）
            let over = (l.users() - 10_000.0).max(0.0);
            calc(
                if over == 0.0 {
                    Some(0.0)
                } else {
                    u("cognitoMau").map(|p| p * over)
                },
                false,
                format!("月 {}人（1 万人までは無料）", fmt_count(l.users())),
                format!("{} monthly users (first 10,000 free)", fmt_count(l.users())),
            )
        }
        "bedrock" => calc(
            None,
            false,
            "モデルと、送る・受け取る文字の量で決まる",
            "Depends on the model and the tokens sent and received",
        ),
        // VPC・サブネットは無料なので並べない。外側の部品とメモも
        _ => return None,
    })
    .map(|mut c| {
        // パブリックのサブネットの EC2・ECS には、公開 IPv4 の料金が足される
        if matches!(n.kind.as_str(), "ec2" | "ecs") && public_subnet(g, n) {
            let k = count(n);
            c.amount = sum(&[c.amount, u("ipv4Hour").map(|p| p * HOURS * k)]);
            c.ja.push_str(" ＋ 公開 IPv4");
            c.en.push_str(" + public IPv4");
        }
        c
    })
}

fn per_request(price: Option<f64>, n: f64, ja: &str, en: &str) -> Calc {
    calc(
        price.map(|p| p * n / 1_000_000.0),
        false,
        format!("{}{ja}", fmt_count(n)),
        format!("{} {en}", fmt_count(n)),
    )
}

/// 100000 → 10 万、1000000 → 100 万（日本語の読みやすい数）。英語の文にも同じ数字を使う。
fn fmt_count(n: f64) -> String {
    let n = n.round() as i64;
    if n >= 100_000_000 {
        format!("{} 億", n / 100_000_000)
    } else if n >= 10_000 {
        format!("{} 万", n / 10_000)
    } else {
        n.to_string()
    }
}

/// 図の月額の見積もり。`region` と `level` は画面から（なければ東京・中）。
pub fn estimate(g: &Graph) -> Estimate {
    let prices: Value = serde_json::from_str(PRICES).unwrap_or(Value::Null);
    let region = if g.region.is_empty() {
        "ap-northeast-1".to_string()
    } else {
        g.region.clone()
    };
    let level = if g.level.is_empty() {
        "medium".to_string()
    } else {
        g.level.clone()
    };
    let empty = Value::Null;
    let table = Table {
        region: prices
            .get("regions")
            .and_then(|r| r.get(&region))
            .unwrap_or(&empty),
    };
    let l = load(&level);
    let en = g.lang == "en";
    let mut out = Estimate {
        region,
        date: prices
            .get("date")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        level,
        ..Default::default()
    };
    for n in &g.nodes {
        let mine = l.for_node(n);
        let Some(c) = one(g, n, &table, &mine) else {
            continue;
        };
        let title = if n.title.trim().is_empty() {
            n.kind.clone()
        } else {
            n.title.trim().to_string()
        };
        match c.amount {
            Some(a) => {
                out.total += a;
                if c.fixed {
                    out.fixed += a;
                }
            }
            None => out.unknown += 1,
        }
        out.items.push(Item {
            id: n.id.clone(),
            title,
            monthly: c.amount,
            fixed: c.fixed,
            detail: if en { c.en } else { c.ja },
            usage: mine.used().into_iter().collect(),
        });
    }
    // 高いものから
    out.items.sort_by(|a, b| {
        b.monthly
            .unwrap_or(-1.0)
            .partial_cmp(&a.monthly.unwrap_or(-1.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(json: &str) -> Graph {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn 数は_万と億で読みやすくする() {
        assert_eq!(fmt_count(100_000.0), "10 万");
        assert_eq!(fmt_count(1_000_000.0), "100 万");
        assert_eq!(fmt_count(500.0), "500");
    }

    #[test]
    fn 単価があれば_固定と使った分を分けて足す() {
        let prices: Value = serde_json::from_str(
            r#"{"unit":{"natHour":0.062,"natGb":0.062,"ipv4Hour":0.005,"lambdaRequestM":0.2,"lambdaGbSecond":0.0000166667}}"#,
        )
        .unwrap();
        let t = Table { region: &prices };
        let g = graph(
            r#"{"nodes":[
              {"id":"natgw-1","kind":"natgw","title":"","props":{}},
              {"id":"lambda-1","kind":"lambda","title":"","props":{"memory":"1024"}}
            ],"edges":[]}"#,
        );
        let l = load("medium");
        let nat = one(&g, &g.nodes[0], &t, &l).unwrap();
        assert!(nat.fixed);
        // 0.062 × 730 ＋ 0.062 × 50 ＋ 0.005 × 730
        assert!((nat.amount.unwrap() - (45.26 + 3.1 + 3.65)).abs() < 0.01);
        let f = one(&g, &g.nodes[1], &t, &l).unwrap();
        assert!(!f.fixed);
        // 100 万回 × 0.2 ＋ 100 万 × 0.2 秒 × 1 GB × 単価
        assert!((f.amount.unwrap() - (0.2 + 200_000.0 * 0.0000166667)).abs() < 0.01);
    }

    #[test]
    fn 単価が見つからない部品は_金額を出さない() {
        let prices = Value::Null;
        let t = Table { region: &prices };
        let g =
            graph(r#"{"nodes":[{"id":"ec2-1","kind":"ec2","title":"","props":{}}],"edges":[]}"#);
        assert_eq!(
            one(&g, &g.nodes[0], &t, &load("small")).unwrap().amount,
            None
        );
    }

    #[test]
    fn 部品ごとに想定の量を変えられ_使った量だけを返す() {
        let g = graph(
            r#"{"nodes":[
              {"id":"lambda-1","kind":"lambda","title":"","props":{"memory":"128"}},
              {"id":"lambda-2","kind":"lambda","title":"","props":{"memory":"128","usage":{"requests":"5000000"}}},
              {"id":"ec2-1","kind":"ec2","title":"","props":{"class":"t3.micro","cfn":{"BlockDeviceMappings":[{"DeviceName":"/dev/xvda","Ebs":{"VolumeSize":30}}]}}}
            ],"edges":[]}"#,
        );
        let e = estimate(&g);
        let item = |id: &str| e.items.iter().find(|i| i.id == id).unwrap();
        assert_eq!(
            item("lambda-1").usage.keys().copied().collect::<Vec<_>>(),
            ["requests"]
        );
        assert_eq!(item("lambda-2").usage["requests"], 5_000_000.0);
        assert!(item("lambda-2").monthly > item("lambda-1").monthly);
        assert!(item("ec2-1").usage.is_empty());
        assert!(item("ec2-1").detail.contains("30 GB"));
    }

    #[test]
    fn 外側の部品とメモは見積もらない() {
        let g = graph(
            r#"{"nodes":[{"id":"user-1","kind":"user","title":"","props":{}},{"id":"note-1","kind":"note","title":"","props":{}}],"edges":[]}"#,
        );
        assert!(estimate(&g).items.is_empty());
    }
}
