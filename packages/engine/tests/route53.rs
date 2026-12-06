//! Route 53 のテスト。apigw・appsync・apprunner との線は、相手の部品が対応済みであることを前提にしている。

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
fn ゾーンだけを出す_ドメインが空なら出さずにお知らせする() {
    let out = generate(&load("route53_alone"));
    assert_eq!(
        block(&out, "Zone1").matches("Name: hozo.example").count(),
        1
    );
    assert!(!has(&out, "Zone2"));
    assert_eq!(
        notice(&out, "pending", "ドメインを入れる").unwrap().ids,
        ["route53-2", "e1"]
    );
    // 出ないゾーンからの線は、何も出さない
    assert!(!out.code.contains("Zone2"));
}

#[test]
fn ドメインの欄は_大文字と最後の点をならす() {
    // 図の値は「Hozo.Example.」
    let out = generate(&load("cloudfront_site"));
    assert!(block(&out, "Zone1").ends_with("Name: hozo.example"));
}

#[test]
fn api_への線は_証明書と独自ドメインとレコードを足す() {
    let g = load("route53_targets");
    let out = generate(&g);
    let cert = block(&out, "Zone1ToApi1Certificate");
    assert!(cert.contains("DomainName: api.hozo.example"));
    assert!(cert.contains("HostedZoneId: !Ref Zone1"));
    let domain = block(&out, "Zone1ToApi1Domain");
    assert!(domain.contains("CertificateArn: !Ref Zone1ToApi1Certificate"));
    let mapping = block(&out, "Zone1ToApi1Mapping");
    assert!(mapping.contains("ApiId: !Ref Api1"));
    assert!(mapping.contains("Stage: !Ref Api1Stage"));
    let record = block(&out, "Zone1ToApi1Record");
    assert!(record.contains("Name: api.hozo.example"));
    assert!(record.contains("DNSName: !GetAtt Zone1ToApi1Domain.RegionalDomainName"));
    // 図にない証明書を足したことを、お知らせに出す
    let n = notice(&out, "adjusted", "Zone1ToApi1Certificate").unwrap();
    assert!(n.text.contains("ネームサーバー"));
    assert_eq!(n.ids, ["e1"]);
    assert_eq!(build::cycle(&build::build(&g).resources), None);
}

#[test]
fn appsync_への線は_証明書をパラメータで受け取る() {
    let out = generate(&load("route53_targets"));
    assert!(
        out.code
            .contains("  Zone1ToGraphqlApi1CertificateArn:\n    Type: String")
    );
    let domain = block(&out, "Zone1ToGraphqlApi1Domain");
    assert!(domain.contains("DomainName: graphql.hozo.example"));
    assert!(domain.contains("CertificateArn: !Ref Zone1ToGraphqlApi1CertificateArn"));
    let link = block(&out, "Zone1ToGraphqlApi1Association");
    assert!(link.contains("ApiId: !GetAtt GraphqlApi1.ApiId"));
    let record = block(&out, "Zone1ToGraphqlApi1Record");
    assert!(record.contains("DNSName: !GetAtt Zone1ToGraphqlApi1Domain.AppSyncDomainName"));
    let n = notice(&out, "adjusted", "Zone1ToGraphqlApi1CertificateArn").unwrap();
    assert!(n.text.contains("us-east-1"));
    assert_eq!(n.ids, ["e2"]);
}

#[test]
fn apprunner_への線は_出さずに理由をお知らせする() {
    let out = generate(&load("route53_targets"));
    let n = notice(&out, "pending", "App Runner の独自ドメイン").unwrap();
    assert_eq!(n.ids, ["e3"]);
    assert!(n.text.contains("Route 53 → アプリ"));
    assert!(!out.code.contains("Zone1ToService1"));
}

#[test]
fn 番号が_1_でない相手には_番号つきの名前を割り当てる() {
    let out = generate(&load("cloudfront_api"));
    assert!(block(&out, "Zone1ToApi2Record").contains("Name: api2.hozo.example"));
    assert!(block(&out, "Zone1ToDistribution2Record").contains("Name: cdn2.hozo.example"));
}

#[test]
fn 英語を選ぶと_お知らせが英語になる() {
    let mut g = load("route53_targets");
    g.lang = "en".into();
    let out = generate(&g);
    assert!(
        notice(
            &out,
            "adjusted",
            "assigned api.hozo.example and added a certificate"
        )
        .is_some()
    );
    assert!(notice(&out, "adjusted", "assigned graphql.hozo.example").is_some());
    assert!(notice(&out, "pending", "cannot set a custom domain on App Runner").is_some());
    let mut g = load("route53_alone");
    g.lang = "en".into();
    assert!(notice(&generate(&g), "pending", "once its domain is filled in").is_some());
}
