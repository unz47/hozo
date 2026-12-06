# prices.json の形（見積もりの単価表）

`apps/web/scripts/prices.mjs` が AWS の Price List（一括ファイル、認証なし）から作る。エンジンの `src/cost.rs` が読む。
すべて USD、オンデマンド、Linux、無料枠は引かない。地域ごとに 1 つのオブジェクト。

```jsonc
{
  "date": "2026-12-05",              // 価格表の版（publicationDate の日付）
  "regions": {
    "ap-northeast-1": {
      "ec2": { "t3.micro": 0.0136 },                 // 1 時間あたり。Shared、Linux、ライセンス込みでない、Used
      "rds": { "postgres|single|db.t4g.micro": 0.025, "postgres|multi|db.t4g.micro": 0.05,
               "mysql|single|…": 0, "aurora-postgresql|db.r6g.large": 0, "aurora-mysql|db.r6g.large": 0 },
      "elasticache": { "redis|cache.t4g.micro": 0, "valkey|cache.t4g.micro": 0, "memcached|cache.t4g.micro": 0 },
      "opensearch": { "t3.small.search": 0 },        // 1 時間あたり
      "unit": {
        "natHour": 0, "natGb": 0,                    // NAT ゲートウェイ：1 時間、処理した 1GB
        "ipv4Hour": 0,                               // 使用中の公開 IPv4 アドレス 1 つの 1 時間
        "albHour": 0, "albLcuHour": 0,
        "fargateVcpuHour": 0, "fargateGbHour": 0,    // Linux/x86
        "lambdaRequestM": 0, "lambdaGbSecond": 0,    // 100 万リクエスト、x86 の GB 秒
        "dynamoWriteM": 0, "dynamoReadM": 0, "dynamoGbMonth": 0,   // オンデマンドの 100 万単位
        "s3GbMonth": 0, "s3Put1k": 0, "s3Get1k": 0,  // Standard の最初の段
        "sqsM": 0, "sqsFifoM": 0, "snsM": 0,
        "httpApiM": 0,                               // HTTP API の 100 万リクエスト（最初の段）
        "kinesisStreamHour": 0, "kinesisGbIn": 0,    // オンデマンド
        "kinesisShardHour": 0,                       // プロビジョンド
        "firehoseGb": 0,
        "cloudfrontGb": 0, "cloudfront10k": 0,       // その地域（日本・米国）の送信 1GB（最初の段）、HTTPS 1 万リクエスト
        "route53Zone": 0, "route53QueryM": 0,
        "wafAcl": 0, "wafRule": 0, "wafM": 0,        // 月あたり、月あたり、100 万リクエスト
        "secretMonth": 0, "secret10k": 0,
        "sfnTransition1k": 0, "sfnExpressM": 0,
        "appsyncM": 0, "ses1k": 0,
        "efsGbMonth": 0,
        "eventsM": 0,                                // カスタムイベント 100 万
        "rdsGp3GbMonth": 0, "auroraGbMonth": 0, "auroraIoM": 0,
        "opensearchGp3GbMonth": 0,
        "cognitoMau": 0                              // 無料枠を超えた MAU 1 人（Essentials の最初の段）
      }
    }
  }
}
```

見つからない値は書かない（キーごと省く）。エンジンは、ない単価を「不明」として扱う。
