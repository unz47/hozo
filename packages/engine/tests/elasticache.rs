//! ElastiCache（キャッシュ）と、処理の部品からの線。

use engine::model::{Graph, Output};
use engine::{build, generate};
use serde_json::json;

fn load(name: &str) -> Graph {
    let path = format!("{}/tests/graphs/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// 変換して、参照・待ちあい・重複がないことも確かめる。
fn run(g: &Graph) -> Output {
    let built = build::build(g);
    assert_eq!(build::dangling(&built), Vec::<String>::new());
    assert_eq!(build::cycle(&built.resources), None);
    assert_eq!(build::duplicates(&built), Vec::<String>::new());
    generate(g)
}

/// 論理 ID `id` のリソースの行。
fn block(out: &Output, id: &str) -> String {
    let b = out.blocks.iter().find(|b| b.id == id);
    let b = b.unwrap_or_else(|| panic!("{id} がない"));
    let lines: Vec<&str> = out.code.lines().collect();
    lines[b.start..b.end].join("\n")
}

fn has(out: &Output, id: &str) -> bool {
    out.blocks.iter().any(|b| b.id == id)
}

/// 部品・線 `id` についての、種類 `kind` のお知らせ。
fn notices<'a>(out: &'a Output, kind: &str, id: &str) -> Vec<&'a str> {
    let all = out.notices.iter().filter(|n| n.kind == kind);
    all.filter(|n| n.ids.iter().any(|i| i == id))
        .map(|n| n.text.as_str())
        .collect()
}

#[test]
fn valkey_と_redis_は_ノード_1_つのレプリケーショングループになる() {
    let out = run(&load("elasticache_alone"));
    let cache = block(&out, "Cache1");
    assert!(cache.contains("Type: AWS::ElastiCache::ReplicationGroup"));
    for line in [
        "Engine: valkey",
        "CacheNodeType: cache.t4g.micro",
        "NumCacheClusters: 1",
        "CacheSubnetGroupName: !Ref Cache1SubnetGroup",
        "- !GetAtt Cache1SecurityGroup.GroupId",
        "Port: 6379",
        // 置かれたサブネットのゾーンに作る
        "- !Select [0, !GetAZs \"\"]",
    ] {
        assert!(cache.contains(line), "{line}");
    }
    let redis = block(&out, "Cache2");
    assert!(redis.contains("Type: AWS::ElastiCache::ReplicationGroup"));
    assert!(redis.contains("Engine: redis") && redis.contains("CacheNodeType: cache.t4g.small"));
    assert!(block(&out, "Cache1SecurityGroup").contains("VpcId: !Ref Vpc1"));
    assert!(!out.code.contains("EngineVersion"));
}

#[test]
fn memcached_は_キャッシュクラスターになる() {
    let out = run(&load("elasticache_alone"));
    let cache = block(&out, "Cache3");
    assert!(cache.contains("Type: AWS::ElastiCache::CacheCluster"));
    for line in [
        "Engine: memcached",
        "NumCacheNodes: 1",
        "CacheSubnetGroupName: !Ref Cache3SubnetGroup",
        "- !GetAtt Cache3SecurityGroup.GroupId",
        "Port: 11211",
        "PreferredAvailabilityZone: !Select [0, !GetAZs \"\"]",
    ] {
        assert!(cache.contains(line), "{line}");
    }
}

#[test]
fn 転送中と保存時の暗号化を有効にして_お知らせに出す() {
    let out = run(&load("elasticache_alone"));
    for id in ["Cache1", "Cache2"] {
        let cache = block(&out, id);
        assert!(cache.contains("TransitEncryptionEnabled: true"), "{id}");
        assert!(cache.contains("AtRestEncryptionEnabled: true"), "{id}");
    }
    let n = notices(&out, "adjusted", "elasticache-1");
    assert_eq!(n.len(), 1, "{n:?}");
    assert!(n[0].contains("サブネットグループ") && n[0].contains("TLS"));
    // Memcached は、保存時の暗号化ができない
    let cache = block(&out, "Cache3");
    assert!(cache.contains("TransitEncryptionEnabled: true"));
    assert!(!cache.contains("AtRestEncryptionEnabled"));
    assert!(notices(&out, "adjusted", "elasticache-3")[0].contains("保存時の暗号化ができません"));
    // 秘密の値（AUTH のトークン）は書かない
    assert!(!out.code.contains("AuthToken") && !out.code.contains("Parameters:"));
}

#[test]
fn サブネットが_1_つでも出て_2_つあれば両方をサブネットグループに入れる() {
    let out = run(&load("elasticache_alone"));
    let group = block(&out, "Cache1SubnetGroup");
    assert!(group.contains("Type: AWS::ElastiCache::SubnetGroup"));
    assert_eq!(group.matches("!Ref Subnet").count(), 1);
    // 先頭は、置かれたサブネット
    let out = run(&load("elasticache_wired"));
    let group = block(&out, "Cache1SubnetGroup");
    assert!(group.contains("        - !Ref Subnet2\n        - !Ref Subnet1"));
    assert!(block(&out, "Cache1").contains("- !Select [1, !GetAZs \"\"]"));
}

#[test]
fn 形が違うサイズは_初期値にして_お知らせに出す() {
    let mut g = load("elasticache_alone");
    g.nodes[2].props.insert("class".into(), json!("t4g.small"));
    g.nodes[3].props.clear();
    let out = run(&g);
    assert!(block(&out, "Cache1").contains("CacheNodeType: cache.t4g.micro"));
    let n = notices(&out, "adjusted", "elasticache-1");
    assert!(
        n.iter()
            .any(|t| t.contains("t4g.small から cache.t4g.micro")),
        "{n:?}"
    );
    // 項目がなければ、どれも初期値（お知らせは増えない）
    let cache = block(&out, "Cache2");
    assert!(cache.contains("Engine: valkey") && cache.contains("CacheNodeType: cache.t4g.micro"));
    assert_eq!(notices(&out, "adjusted", "elasticache-2").len(), 1);
}

#[test]
fn 箱の外に置いたときは出さずに_サブネットに置くと出ると知らせる() {
    let g: Graph = serde_json::from_value(json!({"nodes": [
        {"id": "elasticache-1", "kind": "elasticache", "title": "キャッシュ"},
        {"id": "lambda-1", "kind": "lambda"}
    ], "edges": [{"id": "e1", "source": "lambda-1", "target": "elasticache-1"}]}))
    .unwrap();
    let out = run(&g);
    assert!(!out.code.contains("AWS::ElastiCache::") && !out.code.contains("Cache1"));
    let n = notices(&out, "pending", "elasticache-1");
    assert_eq!(n.len(), 1, "{n:?}");
    assert!(n[0].contains("サブネットの箱に置くと出ます"));
    assert_eq!(notices(&out, "pending", "e1"), n);
}

#[test]
fn 処理の部品からの線は_穴と_接続先の環境変数になり_iam_は足さない() {
    let out = run(&load("elasticache_wired"));
    let hole = block(&out, "Function1ToCache1Ingress");
    assert!(hole.contains("GroupId: !GetAtt Cache1SecurityGroup.GroupId"));
    assert!(hole.contains("SourceSecurityGroupId: !GetAtt Function1SecurityGroup.GroupId"));
    assert!(hole.contains("FromPort: 6379") && hole.contains("ToPort: 6379"));
    assert!(block(&out, "Function1ToCache2Ingress").contains("FromPort: 11211"));

    // 相手が 2 つあるので、環境変数に相手の ID が付く。接続先の属性は、種類で違う
    let f = block(&out, "Function1");
    for line in [
        "CACHE_HOST_CACHE1: !GetAtt Cache1.PrimaryEndPoint.Address",
        "CACHE_PORT_CACHE1: !GetAtt Cache1.PrimaryEndPoint.Port",
        "CACHE_HOST_CACHE2: !GetAtt Cache2.ConfigurationEndpoint.Address",
        "CACHE_PORT_CACHE2: !GetAtt Cache2.ConfigurationEndpoint.Port",
    ] {
        assert!(f.contains(line), "{line}");
    }
    assert!(!out.code.contains("AWS::IAM::Policy"));
    assert!(out.permissions.is_empty());
}

#[test]
fn 箱の外の関数からの線は_コードに出さずに知らせる() {
    let out = run(&load("elasticache_wired"));
    assert!(!has(&out, "Function2ToCache1Ingress"));
    assert!(!block(&out, "Function2").contains("CACHE_HOST"));
    let n = notices(&out, "pending", "e3");
    assert_eq!(n.len(), 1, "{n:?}");
    assert!(n[0].contains("「集計」が VPC の外にあり"));
}

#[test]
fn 英語を選ぶと_お知らせが英語になる() {
    let mut g = load("elasticache_wired");
    g.lang = "en".into();
    let out = run(&g);
    assert!(!out.notices.is_empty());
    for n in &out.notices {
        assert!(
            !n.text.contains('。') && !n.text.contains('「'),
            "{}",
            n.text
        );
    }
    assert!(notices(&out, "adjusted", "elasticache-1")[0].contains("connect with TLS"));
    assert!(notices(&out, "adjusted", "elasticache-2")[0].contains("cannot encrypt data at rest"));
}
