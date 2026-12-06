//! ALB（ロードバランサー）と、そこへつなぐ線（CloudFront・Route 53・WAF）。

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

/// VPC に、パブリックのサブネット（`subnet-1`・`subnet-2`）とプライベートのサブネット（`subnet-3`・`subnet-4`）、
/// NAT ゲートウェイを置き、部品と線を足した図。
fn draw(lang: &str, nodes: Value, edges: Value) -> Graph {
    let mut all = vec![
        json!({"id": "vpc-1", "kind": "vpc", "title": "本番"}),
        json!({"id": "subnet-1", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.0.0/24", "scope": "パブリック"}}),
        json!({"id": "subnet-2", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.1.0/24", "scope": "パブリック"}}),
        json!({"id": "subnet-3", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.2.0/24"}}),
        json!({"id": "subnet-4", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.3.0/24"}}),
        json!({"id": "natgw-1", "kind": "natgw", "parent": "subnet-1"}),
    ];
    all.extend(nodes.as_array().unwrap().iter().cloned());
    serde_json::from_value(json!({"lang": lang, "nodes": all, "edges": edges})).unwrap()
}

/// ロードバランサー（`parent` に置く）と、プライベートのサブネットのコンテナを、線でつないだ図。
fn simple(parent: &str, scheme: &str) -> (Value, Value) {
    let nodes = json!([
        {"id": "alb-1", "kind": "alb", "title": "入口", "parent": parent, "props": {"scheme": scheme}},
        {"id": "ecs-1", "kind": "ecs", "title": "受付", "parent": "subnet-3"}
    ]);
    let edges = json!([{"id": "e1", "source": "alb-1", "target": "ecs-1"}]);
    (nodes, edges)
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
fn インターネット向けは_2_つのパブリックのサブネットにまたがる() {
    let out = run(&load("alb_full"));
    let balancer = block(&out, "LoadBalancer1");
    assert!(balancer.contains("Type: AWS::ElasticLoadBalancingV2::LoadBalancer"));
    assert!(balancer.contains("Type: application"));
    assert!(balancer.contains("Scheme: internet-facing"));
    assert!(balancer.contains("Subnets:\n        - !Ref Subnet1\n        - !Ref Subnet2"));
    assert!(balancer.contains("- !GetAtt LoadBalancer1SecurityGroup.GroupId"));
    // インターネットゲートウェイが VPC に付くのを待つ
    assert!(balancer.contains("DependsOn:\n      - Vpc1GatewayAttachment"));
}

#[test]
fn リスナーは_http_で_だれでも届くことと_https_でないことを知らせる() {
    let out = run(&load("alb_full"));
    let listener = block(&out, "LoadBalancer1Listener");
    assert!(listener.contains("LoadBalancerArn: !Ref LoadBalancer1"));
    assert!(listener.contains("Port: 80") && listener.contains("Protocol: HTTP"));
    let way_in = block(&out, "LoadBalancer1HttpIngress");
    assert!(way_in.contains("GroupId: !GetAtt LoadBalancer1SecurityGroup.GroupId"));
    assert!(way_in.contains("CidrIp: \"0.0.0.0/0\""));
    assert!(way_in.contains("FromPort: 80") && way_in.contains("ToPort: 80"));
    // 開けるのは 80 番だけ
    assert_eq!(
        out.code.matches("0.0.0.0/0").count(),
        3,
        "公開の経路 2 つと、この入口"
    );
    assert!(!out.code.contains("Port: 443"));
    let adjusted = notices(&out, "adjusted", "alb-1");
    assert!(adjusted.iter().any(|t| {
        t.contains("だれでも届きます") && t.contains("HTTPS のリスナーは出していません")
    }));
}

#[test]
fn 最初の振り分け先が既定になり_2_つめからはパスで分ける() {
    let out = run(&load("alb_full"));
    let listener = block(&out, "LoadBalancer1Listener");
    assert!(listener.contains(
        "- Type: forward\n          TargetGroupArn: !Ref LoadBalancer1ToEcsService1TargetGroup"
    ));
    assert!(!has(&out, "LoadBalancer1ToEcsService1Rule"));
    for (i, target) in ["Instance1", "Function1"].iter().enumerate() {
        let rule = block(&out, &format!("LoadBalancer1To{target}Rule"));
        assert!(
            rule.contains("ListenerArn: !Ref LoadBalancer1Listener"),
            "{target}"
        );
        assert!(rule.contains(&format!("Priority: {}", i + 1)), "{target}");
        let path = target.to_lowercase();
        assert!(
            rule.contains(&format!("- \"/{path}\"\n"))
                && rule.contains(&format!("- \"/{path}/*\"")),
            "{rule}"
        );
        assert!(rule.contains(&format!(
            "TargetGroupArn: !Ref LoadBalancer1To{target}TargetGroup"
        )));
    }
    let adjusted = notices(&out, "adjusted", "e2");
    assert!(adjusted.iter().any(|t| {
        t.contains("既定は「受付」")
            && t.contains("/instance1/* は「管理」")
            && t.contains("/function1/* は「通知」")
    }));
}

#[test]
fn コンテナへは_ip_アドレスで振り分け_サービスがリスナーを待つ() {
    let out = run(&load("alb_full"));
    let group = block(&out, "LoadBalancer1ToEcsService1TargetGroup");
    assert!(group.contains("TargetType: ip"));
    assert!(group.contains("VpcId: !Ref Vpc1"));
    assert!(group.contains("Protocol: HTTP") && group.contains("Port: 8080"));
    // 登録はサービスがするので、相手は書かない
    assert!(!group.contains("Targets"));
    let service = block(&out, "EcsService1");
    assert!(service.contains(
        "LoadBalancers:\n        - ContainerName: app\n          ContainerPort: 8080\n          TargetGroupArn: !Ref LoadBalancer1ToEcsService1TargetGroup"
    ));
    assert!(service.contains("DependsOn:\n      - LoadBalancer1Listener"));
    // コンテナのグループに、ロードバランサーのグループからだけ、穴をあける
    let way = block(&out, "LoadBalancer1ToEcsService1Ingress");
    assert!(way.contains("GroupId: !GetAtt EcsService1SecurityGroup.GroupId"));
    assert!(way.contains("SourceSecurityGroupId: !GetAtt LoadBalancer1SecurityGroup.GroupId"));
    assert!(way.contains("FromPort: 8080"));
}

#[test]
fn パスで分けた先のコンテナは_そのルールを待つ() {
    let nodes = json!([
        {"id": "alb-1", "kind": "alb", "parent": "subnet-1"},
        {"id": "ecs-1", "kind": "ecs", "parent": "subnet-3"},
        {"id": "ecs-2", "kind": "ecs", "parent": "subnet-4"}
    ]);
    let edges = json!([
        {"id": "e1", "source": "alb-1", "target": "ecs-1"},
        {"id": "e2", "source": "alb-1", "target": "ecs-2"}
    ]);
    let out = run(&draw("ja", nodes, edges));
    assert!(block(&out, "EcsService1").contains("DependsOn:\n      - LoadBalancer1Listener"));
    assert!(
        block(&out, "EcsService2").contains("DependsOn:\n      - LoadBalancer1ToEcsService2Rule")
    );
    assert!(block(&out, "LoadBalancer1ToEcsService2Rule").contains("- \"/ecsservice2\"\n"));
}

#[test]
fn サーバーへは_すべてのインスタンスに振り分ける() {
    let out = run(&load("alb_full"));
    let group = block(&out, "LoadBalancer1ToInstance1TargetGroup");
    assert!(group.contains("TargetType: instance"));
    assert!(group.contains("Protocol: HTTP") && group.contains("Port: 80"));
    assert!(
        group.contains(
            "Targets:\n        - Id: !Ref Instance1\n        - Id: !Ref Instance1Instance2"
        )
    );
    let way = block(&out, "LoadBalancer1ToInstance1Ingress");
    assert!(way.contains("GroupId: !GetAtt Instance1SecurityGroup.GroupId"));
    assert!(way.contains("FromPort: 80"));
}

#[test]
fn 関数へは_呼び出しの許可を出してから_ターゲットグループを作る() {
    let out = run(&load("alb_full"));
    let permission = block(&out, "LoadBalancer1ToFunction1Permission");
    assert!(permission.contains("Principal: elasticloadbalancing.amazonaws.com"));
    assert!(permission.contains("FunctionName: !GetAtt Function1.Arn"));
    // このアカウントのターゲットグループからだけ（ARN そのものを書くと、待ちあいになる）
    assert!(permission.contains(":${AWS::AccountId}:targetgroup/*"));
    let group = block(&out, "LoadBalancer1ToFunction1TargetGroup");
    assert!(group.contains("TargetType: lambda"));
    assert!(group.contains("- Id: !GetAtt Function1.Arn"));
    assert!(group.contains("DependsOn:\n      - LoadBalancer1ToFunction1Permission"));
    // 関数は VPC の外でよい。ネットワークの設定は足さない
    assert!(!group.contains("VpcId") && !has(&out, "LoadBalancer1ToFunction1Ingress"));
    let p = out.permissions.iter().find(|p| p.edge == "e3").unwrap();
    assert_eq!((p.who.as_str(), p.what.as_str()), ("alb-1", "lambda-1"));
    assert_eq!(p.resource, "LoadBalancer1ToFunction1Permission");
}

#[test]
fn 認証の線は_コードにせずに_理由を知らせる() {
    let out = run(&load("alb_full"));
    let pending = notices(&out, "pending", "e4");
    assert!(pending.len() == 1 && pending[0].contains("HTTPS のリスナーでしか使えず"));
    // ユーザープールには手を加えない
    assert!(!out.code.contains("authenticate-cognito"));
    assert!(!has(&out, "LoadBalancer1ToUserPool1Client"));
    assert!(block(&out, "UserPool1Client").contains("GenerateSecret: false"));
}

#[test]
fn 内部向けは_プライベートのサブネットに置けて_vpc_の中からだけ届く() {
    let (nodes, edges) = simple("subnet-3", "内部");
    let out = run(&draw("ja", nodes, edges));
    let balancer = block(&out, "LoadBalancer1");
    assert!(balancer.contains("Scheme: internal"));
    assert!(balancer.contains("Subnets:\n        - !Ref Subnet3\n        - !Ref Subnet4"));
    assert!(!balancer.contains("DependsOn"));
    let way_in = block(&out, "LoadBalancer1HttpIngress");
    assert!(way_in.contains("CidrIp: !GetAtt Vpc1.CidrBlock"));
    let adjusted = notices(&out, "adjusted", "alb-1");
    assert!(
        adjusted
            .iter()
            .any(|t| t.contains("「本番」の中のアドレスにだけ開けました"))
    );
    assert!(adjusted.iter().all(|t| !t.contains("だれでも")));
}

#[test]
fn インターネット向けをプライベートのサブネットに置くと_出さずに知らせる() {
    let (nodes, edges) = simple("subnet-3", "インターネット向け");
    let out = run(&draw("ja", nodes, edges));
    assert!(!out.code.contains("LoadBalancer1"));
    // コンテナは出る。ロードバランサーの欄は付かない
    assert!(!block(&out, "EcsService1").contains("LoadBalancers"));
    for id in ["alb-1", "e1"] {
        let pending = notices(&out, "pending", id);
        assert!(
            pending.len() == 1
                && pending[0].contains("パブリックのサブネットに移すか、向きを「内部」に"),
            "{id}"
        );
    }
}

#[test]
fn サブネットが_1_つのゾーンにしかないと_出さずに知らせる() {
    let nodes = json!([
        {"id": "vpc-2", "kind": "vpc", "title": "検証"},
        {"id": "subnet-9", "kind": "subnet", "parent": "vpc-2", "props": {"scope": "パブリック"}},
        {"id": "alb-1", "kind": "alb", "title": "入口", "parent": "subnet-9"},
        {"id": "ec2-1", "kind": "ec2", "parent": "subnet-9"}
    ]);
    let edges = json!([{"id": "e1", "source": "alb-1", "target": "ec2-1"}]);
    let out = run(&draw("ja", nodes, edges));
    assert!(!out.code.contains("LoadBalancer1"));
    assert!(has(&out, "Instance1"));
    for id in ["alb-1", "e1"] {
        let pending = notices(&out, "pending", id);
        assert!(
            pending.len() == 1
                && pending[0].contains("「検証」に、パブリックのサブネットをもう 1 つ"),
            "{id}"
        );
    }
}

#[test]
fn 振り分け先がないと_出さずに_つないである線ごと知らせる() {
    let nodes = json!([
        {"id": "alb-1", "kind": "alb", "title": "入口", "parent": "subnet-1"},
        {"id": "route53-1", "kind": "route53"},
        {"id": "waf-1", "kind": "waf"},
        {"id": "cognito-1", "kind": "cognito"}
    ]);
    let edges = json!([
        {"id": "e1", "source": "route53-1", "target": "alb-1"},
        {"id": "e2", "source": "waf-1", "target": "alb-1"},
        {"id": "e3", "source": "alb-1", "target": "cognito-1"}
    ]);
    let out = run(&draw("ja", nodes, edges));
    assert!(!out.code.contains("LoadBalancer1"));
    assert!(
        !has(&out, "Zone1ToLoadBalancer1Record") && !has(&out, "WebAcl1ToLoadBalancer1Association")
    );
    for id in ["alb-1", "e1", "e2", "e3"] {
        let pending = notices(&out, "pending", id);
        assert!(
            pending.len() == 1
                && pending[0].contains("振り分け先（同じ VPC の ECS・EC2 か、Lambda）につなぐと"),
            "{id}：{pending:?}"
        );
    }
}

#[test]
fn サブネットの外では_出さずに知らせる() {
    let nodes = json!([
        {"id": "alb-1", "kind": "alb", "title": "入口"},
        {"id": "lambda-1", "kind": "lambda"}
    ]);
    let edges = json!([{"id": "e1", "source": "alb-1", "target": "lambda-1"}]);
    let out = run(&draw("ja", nodes, edges));
    assert!(!out.code.contains("LoadBalancer1"));
    for id in ["alb-1", "e1"] {
        let pending = notices(&out, "pending", id);
        assert!(
            pending
                .iter()
                .any(|t| t.contains("サブネットの箱に置くと出ます")),
            "{id}"
        );
    }
}

#[test]
fn 別の_vpc_の相手へは_振り分けない() {
    let nodes = json!([
        {"id": "vpc-2", "kind": "vpc", "title": "別"},
        {"id": "subnet-9", "kind": "subnet", "parent": "vpc-2"},
        {"id": "alb-1", "kind": "alb", "title": "入口", "parent": "subnet-1"},
        {"id": "ec2-1", "kind": "ec2", "title": "遠く", "parent": "subnet-9"},
        {"id": "lambda-1", "kind": "lambda", "title": "通知"}
    ]);
    let edges = json!([
        {"id": "e1", "source": "alb-1", "target": "ec2-1"},
        {"id": "e2", "source": "alb-1", "target": "lambda-1"}
    ]);
    let out = run(&draw("ja", nodes.clone(), edges));
    // 届く相手（関数）が、既定の振り分け先になる
    let listener = block(&out, "LoadBalancer1Listener");
    assert!(listener.contains("TargetGroupArn: !Ref LoadBalancer1ToFunction1TargetGroup"));
    assert!(
        !has(&out, "LoadBalancer1ToInstance1TargetGroup")
            && !has(&out, "LoadBalancer1ToFunction1Rule")
    );
    let pending = notices(&out, "pending", "e1");
    assert!(pending.len() == 1 && pending[0].contains("別々の VPC にあり"));

    // 届く相手が 1 つもなければ、ロードバランサーごと出ない
    let edges = json!([{"id": "e1", "source": "alb-1", "target": "ec2-1"}]);
    let out = run(&draw("ja", nodes, edges));
    assert!(!out.code.contains("LoadBalancer1"));
    assert_eq!(notices(&out, "pending", "e1").len(), 1);
}

#[test]
fn route_53_からの線は_エイリアスのレコードになる() {
    let out = run(&load("alb_full"));
    let record = block(&out, "Zone1ToLoadBalancer1Record");
    assert!(record.contains("Type: AWS::Route53::RecordSet"));
    assert!(record.contains("HostedZoneId: !Ref Zone1"));
    assert!(record.contains("Name: app.example.com"));
    assert!(record.contains("DNSName: !GetAtt LoadBalancer1.DNSName"));
    assert!(record.contains("HostedZoneId: !GetAtt LoadBalancer1.CanonicalHostedZoneID"));
    // 証明書は足さない（リスナーが HTTP だけのため）
    assert!(!out.code.contains("AWS::CertificateManager::Certificate"));
    let adjusted = notices(&out, "adjusted", "e5");
    assert!(adjusted.len() == 1 && adjusted[0].contains("app.example.com を割り当てました"));
}

#[test]
fn waf_からの線は_ロードバランサーへの関連付けになる() {
    let out = run(&load("alb_full"));
    assert!(block(&out, "WebAcl1").contains("Scope: REGIONAL"));
    let association = block(&out, "WebAcl1ToLoadBalancer1Association");
    assert!(association.contains("ResourceArn: !Ref LoadBalancer1"));
    assert!(association.contains("WebACLArn: !GetAtt WebAcl1.Arn"));
}

#[test]
fn ロードバランサーに付ける_waf_は_最初の_1_つだけにする() {
    let (mut nodes, mut edges) = simple("subnet-1", "インターネット向け");
    let more = json!([
        {"id": "waf-1", "kind": "waf", "title": "防御"},
        {"id": "waf-2", "kind": "waf", "title": "予備"}
    ]);
    nodes
        .as_array_mut()
        .unwrap()
        .extend(more.as_array().unwrap().iter().cloned());
    let lines = json!([
        {"id": "e2", "source": "waf-1", "target": "alb-1"},
        {"id": "e3", "source": "waf-2", "target": "alb-1"}
    ]);
    edges
        .as_array_mut()
        .unwrap()
        .extend(lines.as_array().unwrap().iter().cloned());
    let out = run(&draw("ja", nodes, edges));
    assert!(has(&out, "WebAcl1ToLoadBalancer1Association"));
    assert!(!has(&out, "WebAcl2ToLoadBalancer1Association"));
    let pending = notices(&out, "pending", "e3");
    assert!(pending.len() == 1 && pending[0].contains("付けられる WAF は 1 つだけ"));
}

#[test]
fn cloudfront_からの線は_ロードバランサーを配信元にする() {
    let out = run(&load("alb_full"));
    let distribution = block(&out, "Distribution1");
    assert!(distribution.contains(
        "- Id: LoadBalancer1\n            DomainName: !GetAtt LoadBalancer1.DNSName\n            CustomOriginConfig:\n              OriginProtocolPolicy: http-only"
    ));
    assert!(distribution.contains("TargetOriginId: LoadBalancer1"));
    // 利用者との間は HTTPS、ロードバランサーとの間は HTTP。応答はためない
    assert!(distribution.contains("ViewerProtocolPolicy: redirect-to-https"));
    assert!(distribution.contains("CachePolicyId: \"4135ea2d-6df8-44a3-9df3-4b5a84be39ad\""));
    let adjusted = notices(&out, "adjusted", "e7");
    assert!(adjusted.len() == 1 && adjusted[0].contains("HTTP でつなぎました"));
}

#[test]
fn cloudfront_の配信元が_2_つめのロードバランサーなら_パスで分ける() {
    let (mut nodes, mut edges) = simple("subnet-1", "インターネット向け");
    let more = json!([
        {"id": "cloudfront-1", "kind": "cloudfront", "title": "配信"},
        {"id": "s3-1", "kind": "s3", "title": "サイト"}
    ]);
    nodes
        .as_array_mut()
        .unwrap()
        .extend(more.as_array().unwrap().iter().cloned());
    let lines = json!([
        {"id": "e2", "source": "cloudfront-1", "target": "alb-1"},
        {"id": "e3", "source": "cloudfront-1", "target": "s3-1"}
    ]);
    edges
        .as_array_mut()
        .unwrap()
        .extend(lines.as_array().unwrap().iter().cloned());
    let out = run(&draw("ja", nodes, edges));
    let distribution = block(&out, "Distribution1");
    assert!(distribution.contains("DefaultCacheBehavior:\n          TargetOriginId: Bucket1"));
    assert!(
        distribution
            .contains("- PathPattern: \"/app/*\"\n            TargetOriginId: LoadBalancer1")
    );
    let adjusted = notices(&out, "adjusted", "e2");
    assert!(adjusted.iter().any(|t| t.contains("/app/* は「入口」")));
}

#[test]
fn 内部向けのロードバランサーは_cloudfront_の配信元にしない() {
    let (mut nodes, mut edges) = simple("subnet-3", "内部");
    nodes
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "cloudfront-1", "kind": "cloudfront", "title": "配信"}));
    edges
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "e2", "source": "cloudfront-1", "target": "alb-1"}));
    let out = run(&draw("ja", nodes, edges));
    assert!(has(&out, "LoadBalancer1") && !has(&out, "Distribution1"));
    let pending = notices(&out, "pending", "e2");
    assert!(
        pending
            .iter()
            .any(|t| t.contains("内部向けのロードバランサーには届かない"))
    );
}

#[test]
fn 英語のときは_お知らせとコメントも英語になる() {
    let mut g = load("alb_full");
    g.lang = "en".into();
    let out = run(&g);
    assert!(out.code.contains("# Listener of 入口 (HTTP)"));
    assert!(out.code.contains("# Way in to 入口"));
    let ids = ["alb-1", "e2", "e4", "e5", "e7"];
    let mine = out
        .notices
        .iter()
        .filter(|n| n.ids.iter().any(|i| ids.contains(&i.as_str())));
    for n in mine {
        assert!(!n.text.contains('。'), "{}", n.text);
    }
    assert!(notices(&out, "pending", "e4")[0].contains("only on an HTTPS listener"));
    assert!(
        notices(&out, "adjusted", "alb-1")
            .iter()
            .any(|t| t.contains("anyone can reach it on port 80"))
    );
}
