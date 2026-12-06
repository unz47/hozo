//! VPC・サブネット・NAT ゲートウェイと、箱の中の関数。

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

fn draw(nodes: Value, edges: Value) -> Graph {
    serde_json::from_value(json!({"nodes": nodes, "edges": edges})).unwrap()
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

fn count(out: &Output, typ: &str) -> usize {
    out.blocks.iter().filter(|b| b.typ == typ).count()
}

/// 部品・線 `id` についての、種類 `kind` のお知らせ。
fn notices<'a>(out: &'a Output, kind: &str, id: &str) -> Vec<&'a str> {
    let all = out.notices.iter().filter(|n| n.kind == kind);
    all.filter(|n| n.ids.iter().any(|i| i == id))
        .map(|n| n.text.as_str())
        .collect()
}

#[test]
fn パブリックのサブネットがあると_外への出入り口が出る() {
    let out = run(&load("vpc_full"));
    assert!(block(&out, "Vpc1").contains("CidrBlock: \"10.0.0.0/16\""));
    assert!(block(&out, "Vpc1").contains("EnableDnsHostnames: true"));
    assert!(has(&out, "Vpc1InternetGateway") && has(&out, "Vpc1GatewayAttachment"));
    // 経路は、ゲートウェイが VPC に付くのを待つ
    let route = block(&out, "Vpc1PublicRoute");
    assert!(route.contains("      - Vpc1GatewayAttachment"));
    assert!(route.contains("GatewayId: !Ref Vpc1InternetGateway"));
    assert!(
        block(&out, "Subnet1RouteTableAssociation")
            .contains("RouteTableId: !Ref Vpc1PublicRouteTable")
    );
}

#[test]
fn ゾーンは_種類ごとに_置いた順に_2_つへ振り分ける() {
    let out = run(&load("vpc_full"));
    // パブリックの 1 つめと、プライベートの 1 つめが、同じゾーンに並ぶ
    for (id, zone) in [("Subnet1", 0), ("Subnet2", 0), ("Subnet3", 1)] {
        let line = format!("AvailabilityZone: !Select [{zone}, !GetAZs \"\"]");
        assert!(block(&out, id).contains(&line), "{id}");
    }
}

#[test]
fn nat_ゲートウェイは_固定の_ip_と_プライベートのサブネットの経路になる() {
    let out = run(&load("vpc_full"));
    let nat = block(&out, "Nat1");
    assert!(nat.contains("AllocationId: !GetAtt Nat1Eip.AllocationId"));
    assert!(nat.contains("SubnetId: !Ref Subnet1"));
    assert!(block(&out, "Nat1Eip").contains("      - Vpc1GatewayAttachment"));
    assert!(block(&out, "Nat1Route").contains("NatGatewayId: !Ref Nat1"));
    for id in ["Subnet2", "Subnet3"] {
        let table = block(&out, &format!("{id}RouteTableAssociation"));
        assert!(table.contains("RouteTableId: !Ref Nat1RouteTable"), "{id}");
    }
    // natgw → external の線は、コードにもお知らせにも出ない
    assert!(out.notices.iter().all(|n| !n.ids.contains(&"e3".into())));
}

#[test]
fn 図にないのに足したものは_vpc_ごとに_1_件のお知らせにまとまる() {
    let out = run(&load("vpc_full"));
    assert_eq!(out.notices.len(), 1, "{:?}", out.notices);
    let n = &out.notices[0];
    assert_eq!(
        (n.kind, n.ids.as_slice()),
        ("adjusted", &["vpc-1".to_string()][..])
    );
    for word in [
        "インターネットゲートウェイ",
        "Elastic IP",
        "セキュリティグループ",
        "アベイラビリティゾーン",
    ] {
        assert!(n.text.contains(word), "{word}");
    }

    let mut g = load("vpc_full");
    g.lang = "en".into();
    let out = run(&g);
    assert_eq!(out.notices.len(), 1);
    assert!(out.notices[0].text.starts_with("Added what \"本番\" needs"));
    assert!(!out.notices[0].text.contains('。'));
}

#[test]
fn サブネットの中の関数は_vpc_につながる() {
    let out = run(&load("vpc_full"));
    let f = block(&out, "Function1");
    assert!(f.contains("VpcConfig:\n        SubnetIds:\n          - !Ref Subnet2"));
    assert!(f.contains("- !GetAtt Function1SecurityGroup.GroupId"));
    // ネットワークの口を作る権限は、管理ポリシーでもらう
    assert!(block(&out, "Function1Role").contains("AWSLambdaVPCAccessExecutionRole"));
    let group = block(&out, "Function1SecurityGroup");
    assert!(group.contains("VpcId: !Ref Vpc1") && !group.contains("Ingress"));
    // 箱の外の関数は、いままでどおり
    assert!(!block(&out, "Function2").contains("VpcConfig"));
    assert!(block(&out, "Function2Role").contains("AWSLambdaBasicExecutionRole"));
    assert_eq!(count(&out, "AWS::EC2::SecurityGroup"), 1);
    // NAT ゲートウェイがあるので、VPC の外のテーブルにも届く
    assert!(notices(&out, "pending", "lambda-1").is_empty());
}

#[test]
fn プライベートに置いた_nat_ゲートウェイは出さずに知らせる() {
    let out = run(&load("vpc_private"));
    assert!(!out.code.contains("Nat1"));
    assert_eq!(count(&out, "AWS::EC2::EIP"), 0);
    let text = notices(&out, "pending", "natgw-1");
    assert!(text[0].contains("プライベートのサブネット「内部 2」"));
    assert!(text[0].contains("パブリックのサブネットに移してください"));
    // 経路のないプライベートのサブネットは、ルートテーブルを持たない（VPC の既定のまま）
    assert!(!has(&out, "Subnet1RouteTableAssociation"));
}

#[test]
fn 出口がないのに_vpc_の外へ線があれば知らせる() {
    let out = run(&load("vpc_private"));
    // プライベートで、NAT ゲートウェイがない
    let text = notices(&out, "pending", "lambda-1");
    assert_eq!(text.len(), 1);
    assert!(text[0].contains("「orders」「S3」「公開の関数」には届きません"));
    assert!(text[0].contains("NAT ゲートウェイを置くか、VPC エンドポイント"));
    for e in ["e1", "e2", "e4"] {
        assert_eq!(notices(&out, "pending", e).len(), 1, "{e}");
    }
    // 線のコード（権限）は出る。NAT ゲートウェイは、勝手に足さない
    assert!(has(&out, "Function1ToTable1Policy"));
    assert_eq!(count(&out, "AWS::EC2::NatGateway"), 0);
    // パブリックのサブネットでも、関数は外へ出られない
    let text = notices(&out, "pending", "lambda-2");
    assert!(text[0].contains("「決済」には届きません") && text[0].contains("公開の IP アドレス"));
    assert_eq!(notices(&out, "pending", "e3").len(), 1);
}

#[test]
fn 重なる_cidr_と範囲の外の_cidr_は_空きへ移して知らせる() {
    let out = run(&load("vpc_private"));
    assert!(block(&out, "Subnet1").contains("CidrBlock: \"10.0.0.0/24\""));
    assert!(block(&out, "Subnet2").contains("CidrBlock: \"10.0.1.0/24\""));
    assert!(block(&out, "Subnet3").contains("CidrBlock: \"10.0.2.0/24\""));
    let text = notices(&out, "adjusted", "vpc-1");
    assert_eq!(text.len(), 1);
    assert!(text[0].contains("「内部 2」10.0.0.0/24 → 10.0.1.0/24（「内部」と重なるため）"));
    assert!(text[0].contains("「公開」192.168.0.9/24 → 10.0.2.0/24（VPC の範囲の外のため）"));
    assert_eq!(notices(&out, "adjusted", "subnet-2"), text);
}

#[test]
fn あとから置いたサブネットが_先に書かれた_cidr_を横取りしない() {
    // 1 つめと 2 つめが重なり、3 つめは 2 つめの移り先になりそうな範囲を、はっきり書いている
    let nodes = json!([
        {"id": "vpc-1", "kind": "vpc"},
        {"id": "subnet-1", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.0.0/24"}},
        {"id": "subnet-2", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.0.128/25"}},
        {"id": "subnet-3", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.1.0/24"}}
    ]);
    let out = run(&draw(nodes, json!([])));
    assert!(block(&out, "Subnet2").contains("CidrBlock: \"10.0.2.0/25\""));
    assert!(block(&out, "Subnet3").contains("CidrBlock: \"10.0.1.0/24\""));
}

#[test]
fn vpc_にじかに置いた関数は_つながずに知らせる() {
    let out = run(&load("vpc_private"));
    assert!(!block(&out, "Function3").contains("VpcConfig"));
    assert!(block(&out, "Function3Role").contains("AWSLambdaBasicExecutionRole"));
    let text = notices(&out, "pending", "lambda-3");
    assert!(text[0].contains("サブネットの箱の中に置くと、つながります"));
}

#[test]
fn cidr_を読めない_vpc_は_中のサブネットごと出さない() {
    let nodes = json!([
        {"id": "vpc-1", "kind": "vpc", "title": "VPC", "props": {"cidr": "10.0.0.0/8"}},
        {"id": "subnet-1", "kind": "subnet", "parent": "vpc-1", "props": {"scope": "パブリック"}},
        {"id": "natgw-1", "kind": "natgw", "parent": "subnet-1"},
        {"id": "lambda-1", "kind": "lambda", "parent": "subnet-1"},
        {"id": "sqs-1", "kind": "sqs"}
    ]);
    let edges = json!([{"id": "e1", "source": "sqs-1", "target": "lambda-1"}]);
    let out = run(&draw(nodes, edges));
    assert_eq!(
        count(&out, "AWS::EC2::VPC") + count(&out, "AWS::EC2::Subnet"),
        0
    );
    assert_eq!(count(&out, "AWS::EC2::NatGateway"), 0);
    // 関数は、VPC につながずに出る。線も出る
    assert!(!block(&out, "Function1").contains("VpcConfig"));
    assert!(has(&out, "Queue1ToFunction1Mapping") || out.code.contains("EventSourceMapping"));
    // お知らせは VPC の 1 件だけで、中の部品と線が入っている
    assert_eq!(out.notices.len(), 1, "{:?}", out.notices);
    let n = &out.notices[0];
    assert_eq!(n.kind, "pending");
    assert!(n.text.contains("CIDR「10.0.0.0/8」") && n.text.contains("/16 から /28"));
    assert_eq!(n.ids, ["vpc-1", "subnet-1", "natgw-1", "lambda-1", "e1"]);
}

#[test]
fn 使えないサブネットは_理由と直し方を知らせる() {
    let nodes = json!([
        {"id": "vpc-1", "kind": "vpc", "title": "VPC", "props": {"cidr": "10.0.0.0/24"}},
        {"id": "subnet-1", "kind": "subnet", "title": "読めない", "parent": "vpc-1", "props": {"cidr": "十"}},
        {"id": "subnet-2", "kind": "subnet", "title": "全部", "parent": "vpc-1", "props": {"cidr": "10.0.0.0/24"}},
        {"id": "subnet-3", "kind": "subnet", "title": "空きなし", "parent": "vpc-1", "props": {"cidr": "10.0.0.0/25"}},
        {"id": "subnet-4", "kind": "subnet", "title": "大きい", "parent": "vpc-1", "props": {"cidr": "10.0.0.0/16"}},
        {"id": "subnet-5", "kind": "subnet", "title": "外", "props": {"cidr": "10.0.9.0/24"}},
        {"id": "lambda-1", "kind": "lambda", "parent": "subnet-5"}
    ]);
    let out = run(&draw(nodes, json!([])));
    assert_eq!(count(&out, "AWS::EC2::Subnet"), 1);
    assert!(has(&out, "Subnet2"));
    assert!(notices(&out, "pending", "subnet-1")[0].contains("CIDR「十」を使えない"));
    assert!(notices(&out, "pending", "subnet-3")[0].contains("/25 の空きがない"));
    assert!(notices(&out, "pending", "subnet-4")[0].contains("/16 の空きがない"));
    let outside = notices(&out, "pending", "subnet-5");
    assert!(outside[0].contains("VPC の箱の中に置くと出ます"));
    // 中の関数は、サブネットのお知らせに入っている（関数からは、重ねて出さない）
    assert_eq!(notices(&out, "pending", "lambda-1"), outside);
    assert!(!block(&out, "Function1").contains("VpcConfig"));
}

#[test]
fn 箱の外の_nat_ゲートウェイは出さずに知らせる() {
    let out = run(&draw(
        json!([{"id": "natgw-1", "kind": "natgw", "title": "NAT"}]),
        json!([]),
    ));
    assert!(out.code.is_empty());
    assert!(
        notices(&out, "pending", "natgw-1")[0].contains("パブリックのサブネットの箱に置くと出ます")
    );
}

#[test]
fn nat_ゲートウェイが_2_つあれば_同じゾーンのものを出口にする() {
    let nodes = json!([
        {"id": "vpc-1", "kind": "vpc"},
        {"id": "subnet-1", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.0.0/24", "scope": "パブリック"}},
        {"id": "subnet-2", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.1.0/24", "scope": "パブリック"}},
        {"id": "subnet-3", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.2.0/24"}},
        {"id": "subnet-4", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.3.0/24"}},
        {"id": "subnet-5", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.4.0/24"}},
        {"id": "natgw-1", "kind": "natgw", "parent": "subnet-1"},
        {"id": "natgw-2", "kind": "natgw", "parent": "subnet-2"},
        {"id": "natgw-3", "kind": "natgw", "parent": "subnet-2"}
    ]);
    let out = run(&draw(nodes, json!([])));
    for (subnet, nat) in [
        ("Subnet3", "Nat1"),
        ("Subnet4", "Nat2"),
        ("Subnet5", "Nat1"),
    ] {
        let table = block(&out, &format!("{subnet}RouteTableAssociation"));
        assert!(
            table.contains(&format!("RouteTableId: !Ref {nat}RouteTable")),
            "{subnet}"
        );
    }
    // 出口にするサブネットのない NAT ゲートウェイは、ルートテーブルを持たない
    assert!(has(&out, "Nat3") && has(&out, "Nat3Eip") && !has(&out, "Nat3RouteTable"));
}
