//! CloudFront のテスト。apigw との線は、相手の部品が対応済みであることを前提にしている。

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

fn notice<'a>(out: &'a Output, kind: &str, word: &str) -> Option<&'a engine::model::Notice> {
    let mut all = out.notices.iter();
    all.find(|n| n.kind == kind && n.text.contains(word))
}

#[test]
fn 配信元のない_cloudfront_は出さずに_つなぐものをお知らせする() {
    let out = generate(&load("cloudfront_alone"));
    assert!(!out.code.contains("AWS::CloudFront::Distribution"));
    let n = notice(&out, "pending", "配信元").unwrap();
    // 部品と、出なかった線（独自ドメイン、WAF）
    assert_eq!(n.ids, ["cloudfront-1", "e1", "e2"]);
    // 出ないディストリビューションを指すものは、残さない
    assert!(!out.code.contains("Distribution1"));
    assert!(out.code.contains("Scope: REGIONAL"));
}

#[test]
fn バケットは公開せずに_oac_とバケットポリシーで通す() {
    let g = load("cloudfront_s3");
    let out = generate(&g);
    let dist = block(&out, "Distribution1");
    assert!(dist.contains("DomainName: !GetAtt Bucket1.RegionalDomainName"));
    assert!(dist.contains("OriginAccessControlId: !GetAtt Distribution1ToBucket1Oac.Id"));
    assert!(dist.contains("PriceClass: PriceClass_100"));
    assert!(dist.contains("ViewerProtocolPolicy: redirect-to-https"));
    // 独自ドメインがなければ、証明書もパラメータも出ない
    assert!(!dist.contains("ViewerCertificate"));
    assert!(!out.code.contains("Parameters:"));
    let policy = block(&out, "Bucket1Policy");
    assert!(policy.contains("Service: cloudfront.amazonaws.com"));
    assert!(policy.contains("Action: s3:GetObject"));
    // このディストリビューションからだけ
    assert!(policy.contains("distribution/${Distribution1}"));
    assert!(!policy.contains("Principal: \"*\""));
    // バケットの公開の止め方は、そのまま
    assert_eq!(block(&out, "Bucket1").matches(": true").count(), 4);
    assert_eq!(out.permissions.len(), 1);
    assert_eq!(out.permissions[0].who, "cloudfront-1");
    assert_eq!(out.permissions[0].actions, ["s3:GetObject"]);
    assert_eq!(build::cycle(&build::build(&g).resources), None);
    assert!(out.notices.is_empty());
}

#[test]
fn 配信元が複数あれば_s3_を既定にして_残りをパスで分ける() {
    let g = load("cloudfront_site");
    let out = generate(&g);
    let dist = block(&out, "Distribution1");
    let default = dist.split("DefaultCacheBehavior:").nth(1).unwrap();
    let (default, rest) = default.split_once("CacheBehaviors:").unwrap();
    assert!(default.contains("TargetOriginId: Bucket1"));
    assert!(rest.contains("PathPattern: \"/api/*\""));
    assert!(rest.contains("TargetOriginId: Api1"));
    assert!(dist.contains("${Api1}.execute-api.${AWS::Region}.${AWS::URLSuffix}"));
    assert!(dist.contains("PriceClass: PriceClass_200"));
    let n = notice(&out, "adjusted", "/api/*").unwrap();
    assert_eq!(n.ids, ["cloudfront-1", "e4", "e5"]);
    // 未対応の相手（ALB）への線は、何も出さない
    assert!(!out.code.contains("Alb"));
    assert_eq!(build::cycle(&build::build(&g).resources), None);
}

#[test]
fn 配信元の行には_もとの線の印が付く() {
    let out = generate(&load("cloudfront_site"));
    let lines: Vec<&str> = out.code.lines().collect();
    let mark = |edge: &str| -> Vec<&str> {
        let all = out.marks.iter().filter(|m| m.owner == edge);
        all.map(|m| lines[m.start].trim()).collect()
    };
    // 配信元の設定と、バケットポリシーの中のステートメント
    assert_eq!(mark("e5"), ["- Id: Bucket1", "- Effect: Allow"]);
    assert_eq!(mark("e4"), ["- Id: Api1", "- PathPattern: \"/api/*\""]);
    assert_eq!(mark("e2"), ["- hozo.example"]);
    assert_eq!(mark("e3"), ["WebACLId: !GetAtt WebAcl1.Arn"]);
}

#[test]
fn 独自ドメインをつなぐと_証明書をパラメータで受け取る() {
    let out = generate(&load("cloudfront_site"));
    assert!(
        out.code
            .contains("Parameters:\n  Distribution1CertificateArn:")
    );
    let dist = block(&out, "Distribution1");
    assert!(dist.contains("Aliases:\n          - hozo.example"));
    assert!(dist.contains("AcmCertificateArn: !Ref Distribution1CertificateArn"));
    let record = block(&out, "Zone1ToDistribution1Record");
    assert!(record.contains("DNSName: !GetAtt Distribution1.DomainName"));
    assert!(record.contains("HostedZoneId: Z2FDTNDATAQYW2"));
    let n = notice(&out, "adjusted", "Distribution1CertificateArn").unwrap();
    assert!(n.text.contains("us-east-1"));
    assert_eq!(n.ids, ["cloudfront-1", "e2"]);
}

#[test]
fn api_だけが配信元なら_最初の線が既定になる() {
    let out = generate(&load("cloudfront_api"));
    let dist = block(&out, "Distribution2");
    let default = dist.split("DefaultCacheBehavior:").nth(1).unwrap();
    let (default, rest) = default.split_once("CacheBehaviors:").unwrap();
    assert!(default.contains("TargetOriginId: Api1"));
    // API の応答はためず、書きこみの呼び出しも通す
    assert!(default.contains("4135ea2d-6df8-44a3-9df3-4b5a84be39ad"));
    assert!(default.contains("- POST"));
    assert!(rest.contains("TargetOriginId: Api2"));
    assert!(dist.contains("ViewerProtocolPolicy: allow-all"));
    assert!(!dist.contains("DefaultRootObject"));
    // 番号が 1 でない CloudFront には、ドメインそのものではなく、番号つきの名前を割り当てる
    assert!(dist.contains("- cdn2.hozo.example"));
}

#[test]
fn 英語を選ぶと_お知らせが英語になる() {
    let mut g = load("cloudfront_site");
    g.lang = "en".into();
    let out = generate(&g);
    assert!(notice(&out, "adjusted", "Split the origins of \"CDN\" by path").is_some());
    assert!(notice(&out, "adjusted", "taken through a parameter").is_some());
    let mut g = load("cloudfront_alone");
    g.lang = "en".into();
    assert!(notice(&generate(&g), "pending", "connected to an origin").is_some());
}
