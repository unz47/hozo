//! WAF のテスト。apigw・appsync との線は、相手の部品が対応済みであることを前提にしている。

use engine::model::{Graph, Output};
use engine::{build, generate};

fn load(name: &str) -> Graph {
    let path = format!("{}/tests/graphs/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// 論理 ID `id` のリソースの行（次の空行まで）。
fn block(out: &Output, id: &str) -> String {
    let b = out.blocks.iter().find(|b| b.id == id).unwrap();
    let lines: Vec<&str> = out.code.lines().collect();
    lines[b.start..b.end].join(
        "
",
    )
}

fn has(out: &Output, id: &str) -> bool {
    out.blocks.iter().any(|b| b.id == id)
}

fn notice<'a>(out: &'a Output, kind: &str, word: &str) -> Option<&'a engine::model::Notice> {
    let mut all = out.notices.iter();
    all.find(|n| n.kind == kind && n.text.contains(word))
}

#[test]
fn つないでいない_waf_は_regional_で出す() {
    let out = generate(&load("waf_alone"));
    let acl = block(&out, "WebAcl1");
    assert!(acl.contains("Scope: REGIONAL"));
    assert!(acl.contains("Allow: {}"));
    assert_eq!(acl.matches("ManagedRuleGroupStatement:").count(), 3);
    // 「標準のルール」を切ると、ルールなしで出す
    assert!(!block(&out, "WebAcl2").contains("Rules:"));
    assert!(out.notices.is_empty());
}

#[test]
fn cloudfront_だけにつなぐと_cloudfront_用にして_us_east_1_をお知らせする() {
    let out = generate(&load("cloudfront_site"));
    assert!(block(&out, "WebAcl1").contains("Scope: CLOUDFRONT"));
    assert!(!has(&out, "WebAcl1Cloudfront"));
    // CloudFront には、関連付けのリソースではなく、ディストリビューションの設定で付ける
    assert!(block(&out, "Distribution1").contains("WebACLId: !GetAtt WebAcl1.Arn"));
    assert!(!out.code.contains("AWS::WAFv2::WebACLAssociation"));
    let n = notice(&out, "adjusted", "スコープ CLOUDFRONT").unwrap();
    assert!(n.text.contains("us-east-1"));
    assert_eq!(n.ids, ["waf-1"]);
}

#[test]
fn http_api_への線は_出さずに理由と直し方をお知らせする() {
    let out = generate(&load("cloudfront_site"));
    let n = notice(&out, "pending", "HTTP API には付けられない").unwrap();
    assert_eq!(n.ids, ["e8"]);
    assert!(n.text.contains("CloudFront につないでください"));
    assert!(!out.code.contains("WebAcl1ToApi1"));
}

#[test]
fn appsync_には関連付けで付ける_出ない_cloudfront_は数えない() {
    let out = generate(&load("waf_regional"));
    assert!(block(&out, "WebAcl1").contains("Scope: REGIONAL"));
    let link = block(&out, "WebAcl1ToGraphqlApi1Association");
    assert!(link.contains("ResourceArn: !GetAtt GraphqlApi1.Arn"));
    assert!(link.contains("WebACLArn: !GetAtt WebAcl1.Arn"));
    // 配信元のない CloudFront はコードに出ないので、CloudFront 用の WAF も作らない
    assert!(!out.code.contains("CLOUDFRONT"));
    // WAF についてのお知らせは出ない（相手の部品のお知らせは、ここでは見ない）
    assert!(
        out.notices
            .iter()
            .all(|n| !n.ids.contains(&"waf-1".to_string()))
    );
}

#[test]
fn cloudfront_とそれ以外の両方につなぐと_waf_を_2_つに分ける() {
    let g = load("waf_both");
    let out = generate(&g);
    assert!(block(&out, "WebAcl1").contains("Scope: REGIONAL"));
    let second = block(&out, "WebAcl1Cloudfront");
    assert!(second.contains("Scope: CLOUDFRONT"));
    // ルールは同じ。メトリクスの名前は重ならない
    assert_eq!(second.matches("ManagedRuleGroupStatement:").count(), 3);
    assert!(second.contains("MetricName: WebAcl1Cloudfront\n"));
    assert!(block(&out, "Distribution1").contains("WebACLId: !GetAtt WebAcl1Cloudfront.Arn"));
    assert!(
        block(&out, "WebAcl1ToGraphqlApi1Association").contains("WebACLArn: !GetAtt WebAcl1.Arn")
    );
    let n = notice(&out, "adjusted", "2 つに分けました").unwrap();
    assert!(n.text.contains("us-east-1"));
    assert_eq!(build::cycle(&build::build(&g).resources), None);
}

#[test]
fn 英語を選ぶと_お知らせが英語になる() {
    let mut g = load("waf_both");
    g.lang = "en".into();
    assert!(notice(&generate(&g), "adjusted", "into two web ACLs").is_some());
    let mut g = load("cloudfront_site");
    g.lang = "en".into();
    let out = generate(&g);
    assert!(notice(&out, "adjusted", "made for CloudFront").is_some());
    assert!(notice(&out, "pending", "cannot be attached to an HTTP API").is_some());
}
