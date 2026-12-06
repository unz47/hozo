//! OpenSearch（VPC の中のドメイン）と、処理の部品からの線。

use engine::model::{Graph, Output};
use engine::{build, generate};
use serde_json::{Value, json};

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

/// VPC に、プライベートのサブネットを `subnets` 個置き、1 つめにドメインを入れた図。
fn domain(subnets: usize, props: Value) -> Graph {
    let mut nodes = vec![json!({"id": "vpc-1", "kind": "vpc"})];
    for i in 1..=subnets {
        nodes.push(
            json!({"id": format!("subnet-{i}"), "kind": "subnet", "parent": "vpc-1",
            "props": {"cidr": format!("10.0.{i}.0/24")}}),
        );
    }
    nodes.push(
        json!({"id": "opensearch-1", "kind": "opensearch", "title": "検索",
        "parent": "subnet-1", "props": props}),
    );
    serde_json::from_value(json!({"nodes": nodes, "edges": []})).unwrap()
}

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
fn サブネットに置くと_vpc_の中のドメインが出る() {
    let out = run(&load("opensearch_alone"));
    let d = block(&out, "SearchDomain1");
    assert!(d.contains("Type: AWS::OpenSearchService::Domain"));
    assert!(d.contains("InstanceType: t3.small.search") && d.contains("InstanceCount: 1"));
    // 1 台は、置かれたサブネットだけにつなぐ
    assert!(!d.contains("ZoneAwarenessEnabled"));
    assert!(d.contains("SubnetIds:\n          - !Ref Subnet1\n        SecurityGroupIds:"));
    assert!(d.contains("- !GetAtt SearchDomain1SecurityGroup.GroupId"));
    assert!(block(&out, "SearchDomain1SecurityGroup").contains("VpcId: !Ref Vpc1"));
    // t3 は EBS が要る
    assert!(d.contains("EBSEnabled: true") && d.contains("VolumeType: gp3"));
}

#[test]
fn 暗号化と_https_の強制は_いつも入り_バージョンとアクセスポリシーは書かない() {
    let out = run(&load("opensearch_alone"));
    let d = block(&out, "SearchDomain1");
    assert!(d.contains("EncryptionAtRestOptions:\n        Enabled: true"));
    assert!(d.contains("NodeToNodeEncryptionOptions:\n        Enabled: true"));
    assert!(d.contains("EnforceHTTPS: true"));
    assert!(d.contains("TLSSecurityPolicy: Policy-Min-TLS-1-2-PFS-2023-10"));
    // バージョンを固定しない。だれでも通すアクセスポリシーも付けない
    assert!(!d.contains("EngineVersion") && !d.contains("AccessPolicies"));
    assert!(!out.code.contains("0.0.0.0/0") && !out.code.contains("CidrIp"));
}

#[test]
fn 箱の外のドメインは_コードに出さずに_置く場所を知らせる() {
    let out = run(&load("opensearch_alone"));
    assert!(!has(&out, "SearchDomain2") && !has(&out, "SearchDomain2SecurityGroup"));
    let text = notices(&out, "pending", "opensearch-2");
    assert_eq!(text.len(), 1);
    assert!(text[0].contains("「箱の外」") && text[0].contains("サブネットの箱に置くと出ます"));
}

#[test]
fn サービスリンクロールは_スタックで作らずに_お知らせに出す() {
    let mut g = load("opensearch_alone");
    let out = run(&g);
    assert!(!out.code.contains("AWS::IAM::ServiceLinkedRole"));
    let text = notices(&out, "adjusted", "opensearch-1");
    assert_eq!(text.len(), 1);
    assert!(text[0].contains("AWSServiceRoleForAmazonOpenSearchService"));
    assert!(text[0].contains("--aws-service-name opensearchservice.amazonaws.com"));
    // 出ないドメインについては、知らせない
    assert!(notices(&out, "adjusted", "opensearch-2").is_empty());
    g.lang = "en".into();
    let out = run(&g);
    let text = notices(&out, "adjusted", "opensearch-1");
    assert!(text[0].contains("service-linked role") && text[0].contains("create the role first"));
    assert!(notices(&out, "pending", "opensearch-2")[0].contains("Place it in a subnet box"));
}

#[test]
fn 偶数の台数は_サブネットが_2_つのゾーンにあれば_分けて置く() {
    let out = run(&load("opensearch_wired"));
    let d = block(&out, "SearchDomain1");
    assert!(d.contains("InstanceType: r6g.large.search") && d.contains("InstanceCount: 2"));
    assert!(d.contains("ZoneAwarenessEnabled: true") && d.contains("AvailabilityZoneCount: 2"));
    assert!(d.contains("SubnetIds:\n          - !Ref Subnet1\n          - !Ref Subnet2\n"));
    // 図にないサブネットを使ったことを知らせる
    let text = notices(&out, "adjusted", "opensearch-1");
    assert!(
        text.iter()
            .any(|t| t.contains("「内部 B」") && t.contains("2 つのアベイラビリティゾーン"))
    );
}

#[test]
fn サブネットが_1_つなら_複数台でも_そのサブネットだけに置く() {
    // サブネットを勝手に増やさない。ゾーンに分けないので、サブネットは 1 つだけ渡す
    let out = run(&domain(1, json!({"count": "2"})));
    let d = block(&out, "SearchDomain1");
    assert!(d.contains("InstanceCount: 2") && !d.contains("ZoneAwarenessEnabled"));
    assert!(d.contains("SubnetIds:\n          - !Ref Subnet1\n        SecurityGroupIds:"));
    assert_eq!(notices(&out, "adjusted", "opensearch-1").len(), 1);
}

#[test]
fn 奇数の台数は_1_つのゾーンに置いて_理由を知らせる() {
    let mut g = domain(2, json!({"count": "3"}));
    let out = run(&g);
    let d = block(&out, "SearchDomain1");
    assert!(d.contains("InstanceCount: 3") && !d.contains("ZoneAwarenessEnabled"));
    assert!(!d.contains("!Ref Subnet2"));
    let text = notices(&out, "adjusted", "opensearch-1");
    assert!(
        text.iter()
            .any(|t| t.contains("3 台") && t.contains("台数を偶数にすると"))
    );
    g.lang = "en".into();
    let text = run(&g);
    let text = notices(&text, "adjusted", "opensearch-1");
    assert!(text.iter().any(|t| t.contains("Make the count even")));
    // 1 台のときは、分けない理由を知らせるまでもない
    let out = run(&domain(2, json!({"count": "1"})));
    assert_eq!(notices(&out, "adjusted", "opensearch-1").len(), 1);
}

#[test]
fn 項目が空や読めない値のときは_初期値で出す() {
    let out = run(&domain(1, json!({"class": " ", "count": "たくさん"})));
    let d = block(&out, "SearchDomain1");
    assert!(d.contains("InstanceType: t3.small.search") && d.contains("InstanceCount: 1"));
    let out = run(&domain(1, json!({"count": "0"})));
    assert!(block(&out, "SearchDomain1").contains("InstanceCount: 1"));
}

#[test]
fn 本体にディスクを持つサイズには_ebs_を付けない() {
    for class in ["i3.large.search", "r6gd.large.search"] {
        let out = run(&domain(1, json!({"class": class})));
        assert!(
            !block(&out, "SearchDomain1").contains("EBSOptions"),
            "{class}"
        );
    }
    let out = run(&domain(1, json!({"class": "m6g.large.search"})));
    assert!(block(&out, "SearchDomain1").contains("EBSOptions"));
}

#[test]
fn 関数からの線は_443_の穴と_線の向きに合わせた権限を足す() {
    let out = run(&load("opensearch_wired"));
    let hole = block(&out, "Function1ToSearchDomain1Ingress");
    assert!(hole.contains("GroupId: !GetAtt SearchDomain1SecurityGroup.GroupId"));
    assert!(hole.contains("SourceSecurityGroupId: !GetAtt Function1SecurityGroup.GroupId"));
    assert!(hole.contains("FromPort: 443") && hole.contains("ToPort: 443"));
    // 書くだけ：読むアクションは入らない
    let write = block(&out, "Function1ToSearchDomain1Policy");
    assert!(write.contains("- !Ref Function1Role"));
    assert!(write.contains("es:ESHttpPut") && write.contains("es:ESHttpDelete"));
    assert!(!write.contains("es:ESHttpGet"));
    assert!(write.contains("Resource: !Sub \"${SearchDomain1.Arn}/*\""));
    // 読むだけ：書きこみのアクションは入らず、POST は検索の入口だけ
    let read = block(&out, "Function2ToSearchDomain1Policy");
    assert!(read.contains("es:ESHttpGet") && read.contains("es:ESHttpHead"));
    assert!(!read.contains("es:ESHttpPut") && !read.contains("es:ESHttpDelete"));
    assert!(read.contains("Action: es:ESHttpPost\n            Resource:\n              - !Sub \"${SearchDomain1.Arn}/_search\""));
    // ドメインそのものの設定を変える権限は、どちらにもない
    assert!(!out.code.contains("es:*") && !out.code.contains("es:UpdateDomainConfig"));
    assert!(
        block(&out, "Function1")
            .contains("OPENSEARCH_ENDPOINT: !GetAtt SearchDomain1.DomainEndpoint")
    );
    let p = out.permissions.iter().find(|p| p.edge == "e2").unwrap();
    assert_eq!(
        (p.who.as_str(), p.what.as_str()),
        ("lambda-2", "opensearch-1")
    );
    assert_eq!(p.verbs, ["read"]);
    assert_eq!(p.resource, "Function2ToSearchDomain1Policy");
}

#[test]
fn 箱の外の関数からの線は_コードに出さずに_理由を知らせる() {
    let mut g = load("opensearch_wired");
    let out = run(&g);
    assert!(!has(&out, "Function3ToSearchDomain1Ingress"));
    assert!(!has(&out, "Function3ToSearchDomain1Policy"));
    assert!(!block(&out, "Function3").contains("OPENSEARCH_ENDPOINT"));
    assert!(out.permissions.iter().all(|p| p.edge != "e3"));
    let text = notices(&out, "pending", "e3");
    assert_eq!(text.len(), 1);
    assert!(text[0].contains("「外」が VPC の外にあり"));
    g.lang = "en".into();
    assert!(notices(&run(&g), "pending", "e3")[0].contains("is outside the VPC"));
}

#[test]
fn 出ないドメインへの線は_ドメインのお知らせに入る() {
    let g: Graph = serde_json::from_value(json!({"nodes": [
        {"id": "lambda-1", "kind": "lambda"},
        {"id": "opensearch-1", "kind": "opensearch", "title": "検索"}
    ], "edges": [{"id": "e1", "source": "lambda-1", "target": "opensearch-1"}]}))
    .unwrap();
    let out = run(&g);
    assert!(!out.code.contains("SearchDomain1"));
    assert!(out.permissions.is_empty());
    let n = out.notices.iter().find(|n| n.kind == "pending").unwrap();
    assert_eq!(n.ids, ["opensearch-1", "e1"]);
}
