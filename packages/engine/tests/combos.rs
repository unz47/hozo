//! 部品どうしの組み合わせの検証。
//!
//! 図の側で引ける線（`tests/graphs/targets.json`。`parts.ts` の `TARGETS` の写し）から図を作り、
//! どの図でも次のことを確かめる。
//!
//! - 参照（`Ref`・`GetAtt`・`Sub`・`DependsOn`）が、実在するリソースかパラメータを指している
//! - 待ちあい（循環）がない
//! - 論理 ID とパラメータの名前が重複していない
//! - 権限の記録とお知らせが、実在するリソース・部品・線を指している
//! - cfn-lint では見つからない、AWS 側の制約を破っていない（`limits`。別々の VPC のものを一緒に使う、
//!   同じゾーンのサブネットを 2 つ指す、1 つしか持てないものの重複、など）
//!
//! cfn-lint は遅いので、ふだんのテストには入れていない。次で流す（`uvx` が要る）：
//!
//! ```sh
//! cargo test --test combos cfn_lint -- --ignored --nocapture
//! ```
//!
//! CDK と Terraform の出力も、同じ図で確かめる（道具の用意は `support/formats.rs` の説明を見る）：
//!
//! ```sh
//! HOZO_CDK_DIR=… cargo test --test combos cdk_ -- --ignored --nocapture
//! HOZO_TF_DIR=… cargo test --test combos terraform_ -- --ignored --nocapture
//! ```

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::process::Command;

use engine::ir::{Resource, Val};
use engine::model::Graph;
use engine::{build, generate, parts};
use serde_json::{Map, Value, json};

#[path = "support/formats.rs"]
mod formats;

/// `parts.ts` の写し。
struct Spec {
    /// 引ける線（source、target）。未対応の部品のものも入っている。
    targets: Vec<(String, String)>,
    /// 項目の初期値。
    fields: Map<String, Value>,
}

fn spec() -> Spec {
    let path = format!("{}/tests/graphs/targets.json", env!("CARGO_MANIFEST_DIR"));
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut targets = Vec::new();
    for (source, list) in doc["targets"].as_object().unwrap() {
        for target in list.as_array().unwrap() {
            targets.push((source.clone(), target.as_str().unwrap().to_string()));
        }
    }
    Spec {
        targets,
        fields: doc["fields"].as_object().unwrap().clone(),
    }
}

/// 対応済み（論理 ID が付く）の部品か。
fn supported(kind: &str) -> bool {
    parts::of(kind).and_then(|p| p.prefix()).is_some()
}

impl Spec {
    /// 対応済みの部品どうしで引ける線。
    fn pairs(&self) -> Vec<(&str, &str)> {
        let all = self.targets.iter().map(|(a, z)| (a.as_str(), z.as_str()));
        all.filter(|(a, z)| supported(a) && supported(z)).collect()
    }

    fn goes(&self, a: &str, z: &str) -> bool {
        self.targets.iter().any(|(s, t)| s == a && t == z)
    }

    /// 部品。項目は初期値に `over` を重ねたもの。
    fn node(&self, kind: &str, n: usize, over: &Value) -> Value {
        let mut props = self.fields[kind].as_object().cloned().unwrap_or_default();
        if let Some(over) = over.as_object() {
            props.extend(over.clone());
        }
        json!({"id": format!("{kind}-{n}"), "kind": kind, "title": format!("{kind} {n}"), "props": props})
    }
}

/// 初期値と違う項目の組（部品の種類ごと）。
fn variants(kind: &str) -> Vec<Value> {
    match kind {
        "lambda" => vec![
            json!({"runtime": "python3.13", "timeout": "120"}),
            json!({"runtime": "java21", "memory": "1024"}),
        ],
        "dynamodb" => vec![json!({"billing": "プロビジョンド", "pk": "input"})],
        "s3" => vec![json!({"versioning": true, "block": false})],
        "sqs" => vec![json!({"fifo": true, "visibility": "5"})],
        "sns" => vec![json!({"fifo": true})],
        "eventbridge" => vec![json!({"kind": "スケジュール"})],
        "apigw" => vec![
            json!({"type": "REST", "auth": "IAM"}),
            json!({"auth": "JWT"}),
        ],
        "cognito" => vec![json!({"signin": "ユーザー名", "mfa": true})],
        "stepfunctions" => vec![json!({"type": "高速"})],
        "bedrock" => vec![
            json!({"model": "anthropic.claude-3-5-haiku-20241022-v1:0"}),
            json!({"model": "us.anthropic.claude-3-5-haiku-20241022-v1:0"}),
            json!({"model": "${Oops}"}),
        ],
        "kinesis" => vec![json!({"mode": "プロビジョンド"})],
        "firehose" => vec![json!({"buffer": "60"})],
        "cloudfront" => vec![json!({"https": false, "price": "北米・欧州"})],
        "route53" => vec![json!({"domain": ""}), json!({"domain": "Hozo.Example."})],
        "waf" => vec![json!({"managed": false})],
        "appsync" => vec![json!({"auth": "IAM"}), json!({"auth": "Cognito"})],
        "secrets" => vec![json!({"rotate": true})],
        "ses" => vec![json!({"domain": "mail.hozo.test"})],
        "apprunner" => vec![json!({"cpu": "1 vCPU", "memory": "1000"})],
        "alb" => vec![json!({"scheme": "内部"})],
        "ecs" => vec![
            json!({"cpu": "1 vCPU", "memory": "3000", "count": "3"}),
            json!({"count": "0", "memory": "99999"}),
        ],
        "ec2" => vec![
            json!({"class": "t3.small", "count": "3"}),
            json!({"class": " ", "count": "99"}),
        ],
        "rds" => vec![
            json!({"engine": "MySQL", "multiAz": true}),
            json!({"engine": "Aurora PostgreSQL"}),
            json!({"engine": "Aurora MySQL", "multiAz": true, "class": "db.r6g.large"}),
            json!({"engine": "Aurora PostgreSQL", "class": "db.m5.large"}),
        ],
        "elasticache" => vec![
            json!({"engine": "Redis OSS"}),
            json!({"engine": "Memcached"}),
            json!({"class": "large"}),
        ],
        "opensearch" => vec![
            json!({"count": "2"}),
            json!({"class": "i3.large.search", "count": "3"}),
        ],
        "efs" => vec![json!({"encrypted": false})],
        "vpc" => vec![
            json!({"cidr": "172.16.0.0/20"}),
            json!({"cidr": "10.0.0.0/26"}),
            json!({"cidr": "10.0.0.0/8"}),
        ],
        "subnet" => vec![
            json!({"scope": "パブリック"}),
            json!({"cidr": "10.0.1.0/24"}),
            json!({"cidr": "10.0.2.77/26", "scope": "パブリック"}),
            json!({"cidr": "192.168.0.0/28"}),
            json!({"cidr": "subnet"}),
        ],
        _ => vec![],
    }
}

fn graph(lang: &str, nodes: Vec<Value>, edges: Vec<Value>) -> Value {
    json!({"lang": lang, "nodes": nodes, "edges": edges})
}

fn edge(i: usize, source: &str, target: &str, access: Option<&str>) -> Value {
    match access {
        Some(access) => {
            json!({"id": format!("e{i}"), "source": source, "target": target, "access": access})
        }
        None => json!({"id": format!("e{i}"), "source": source, "target": target}),
    }
}

fn boxed(mut node: Value, parent: &str) -> Value {
    node["parent"] = json!(parent);
    node
}

/// VPC の中でしか動かない部品（サブネットに置かれるまで、コードに出ない）。
const VPC_ONLY: [&str; 7] = [
    "alb",
    "ecs",
    "ec2",
    "rds",
    "elasticache",
    "opensearch",
    "efs",
];

/// 箱に入る部品か（関数は、箱の外でも動く）。
fn nests(kind: &str) -> bool {
    kind == "lambda" || VPC_ONLY.contains(&kind)
}

fn kind_of(node: &Value) -> &str {
    node["kind"].as_str().unwrap()
}

/// 箱の形。
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    /// VPC に、パブリック（`subnet-1`・`subnet-3`）とプライベート（`subnet-2`・`subnet-4`）が 2 つずつ。
    Full,
    /// パブリック（`subnet-1`）とプライベート（`subnet-2`）が 1 つずつ。2 つのゾーンが要る部品は出ない。
    OneZone,
    /// サブネットはあるが、部品は VPC にじかに置く。
    Direct,
    /// VPC が 2 つ。最初の線の target は、もう 1 つの VPC（サブネットは番号に 4 を足したもの）に置く。
    Split,
}

/// 箱。`nat` は、NAT ゲートウェイを置くサブネット。
fn network(spec: &Spec, nat: Option<&str>, shape: Shape) -> Vec<Value> {
    let subnet = |n: usize, vpc: &str, third: usize| {
        let scope = if n % 2 == 1 {
            "パブリック"
        } else {
            "プライベート"
        };
        let over = json!({"scope": scope, "cidr": format!("10.0.{third}.0/24")});
        boxed(spec.node("subnet", n, &over), vpc)
    };
    let mut nodes = vec![
        spec.node("vpc", 1, &json!({})),
        subnet(1, "vpc-1", 0),
        subnet(2, "vpc-1", 1),
    ];
    if shape != Shape::OneZone {
        nodes.push(subnet(3, "vpc-1", 2));
        nodes.push(subnet(4, "vpc-1", 3));
    }
    if shape == Shape::Split {
        nodes.push(spec.node("vpc", 2, &json!({})));
        nodes.extend((5..=8).map(|n| subnet(n, "vpc-2", n - 5)));
    }
    if let Some(subnet) = nat {
        nodes.push(boxed(spec.node("natgw", 1, &json!({})), subnet));
    }
    nodes
}

/// 図に箱を足して、箱に入る部品のうち `inside` が選んだものを、`home` のサブネットに入れる。
/// インターネット向けのロードバランサーは、いつもパブリックのサブネット（`subnet-1`）に入れる。
fn nest(
    spec: &Spec,
    g: &Value,
    lang: &str,
    nat: Option<&str>,
    home: &str,
    shape: Shape,
    inside: &dyn Fn(&Value) -> bool,
) -> Value {
    let mut nodes = network(spec, nat, shape);
    let edges = g["edges"].as_array().unwrap().clone();
    let far = edges.first().map(|e| e["target"].clone());
    for node in g["nodes"].as_array().unwrap() {
        if !nests(kind_of(node)) || !inside(node) {
            nodes.push(node.clone());
            continue;
        }
        let facing = kind_of(node) == "alb" && node["props"]["scheme"] != "内部";
        let subnet = if facing { "subnet-1" } else { home };
        let n: usize = subnet.strip_prefix("subnet-").unwrap().parse().unwrap();
        let parent = match shape {
            Shape::Direct => "vpc-1".to_string(),
            Shape::Split if far.as_ref() == Some(&node["id"]) => format!("subnet-{}", n + 4),
            _ => subnet.to_string(),
        };
        nodes.push(boxed(node.clone(), &parent));
    }
    graph(lang, nodes, edges)
}

fn parse(g: &Value) -> Graph {
    serde_json::from_value(g.clone()).unwrap()
}

/// 図を変換して、決まりに合わないところを返す。なければ空。
fn problems(g: &Value) -> Vec<String> {
    let graph = parse(g);
    let built = build::build(&graph);
    let mut found = Vec::new();
    for d in build::dangling(&built) {
        found.push(format!("存在しないものへの参照：{d}"));
    }
    if let Some(id) = build::cycle(&built.resources) {
        found.push(format!("待ちあい：{id}"));
    }
    for id in build::duplicates(&built) {
        found.push(format!("重複：{id}"));
    }
    let resources: HashSet<&str> = built.resources.iter().map(|r| r.id.as_str()).collect();
    let nodes: HashSet<&str> = graph.nodes.iter().map(|n| n.id.as_str()).collect();
    let edges: HashSet<&str> = graph.edges.iter().map(|e| e.id.as_str()).collect();
    for p in &built.permissions {
        if !resources.contains(p.resource.as_str()) {
            found.push(format!(
                "権限の記録が、出ていないリソースを指す：{}",
                p.resource
            ));
        }
        if !edges.contains(p.edge.as_str())
            || !nodes.contains(p.who.as_str())
            || !nodes.contains(p.what.as_str())
        {
            found.push(format!("権限の記録が、図にないものを指す：{}", p.edge));
        }
        if p.actions.is_empty() || p.verbs.is_empty() {
            found.push(format!("権限の記録が空：{}", p.edge));
        }
    }
    for n in &built.notices {
        if n.text.trim().is_empty() || n.ids.is_empty() {
            found.push("お知らせが空".to_string());
        }
        for id in &n.ids {
            if !nodes.contains(id.as_str()) && !edges.contains(id.as_str()) {
                found.push(format!("お知らせが、図にないものを指す：{id}"));
            }
        }
        // 言葉が混ざっていないか。目印は、日本語の句点とかぎかっこ（部品の名前は、この検査では英数字だけ）
        let japanese = n.text.contains('。') || n.text.contains('「');
        if (graph.lang == "en") == japanese && n.kind == "adjusted" {
            found.push(format!("お知らせの言葉が違う：{}", n.text));
        }
    }
    for res in &built.resources {
        let mut waits = HashSet::new();
        if !res.depends_on.iter().all(|d| waits.insert(d)) {
            found.push(format!("DependsOn に同じものが 2 回：{}", res.id));
        }
        for owner in &res.owners {
            if !nodes.contains(owner.as_str()) && !edges.contains(owner.as_str()) {
                found.push(format!("リソースの持ち主が図にない：{} ← {owner}", res.id));
            }
        }
    }
    found.extend(limits(&built.resources));
    // 同じ入力には、同じ出力
    if generate(&graph).code != generate(&parse(g)).code {
        found.push("出力が毎回違う".to_string());
    }
    found
}

/// 線の印（`Owned`）を外す。
fn peel(v: &Val) -> &Val {
    match v {
        Val::Owned(_, inner) => peel(inner),
        other => other,
    }
}

/// 欄をたどる。
fn get<'a>(v: &'a Val, keys: &[&str]) -> Option<&'a Val> {
    let mut at = peel(v);
    for key in keys {
        let Val::Map(entries) = at else { return None };
        at = peel(&entries.iter().find(|(k, _)| k == key)?.1);
    }
    Some(at)
}

fn items(v: Option<&Val>) -> Vec<&Val> {
    match v.map(peel) {
        Some(Val::List(all)) => all.iter().map(peel).collect(),
        _ => Vec::new(),
    }
}

/// `!Ref`・`!GetAtt` が指す論理 ID。
fn id_of(v: Option<&Val>) -> Option<&str> {
    match v.map(peel) {
        Some(Val::Ref(id) | Val::GetAtt(id, _)) => Some(id),
        _ => None,
    }
}

/// 同じものが 2 回出てくる値。
fn repeated<T: std::hash::Hash + Eq + Clone + std::fmt::Debug>(all: &[T]) -> Option<T> {
    let mut seen = HashSet::new();
    all.iter().find(|v| !seen.insert(*v)).cloned()
}

/// cfn-lint では見つからない、AWS 側の制約。破っていれば、スタックの作成に失敗する（か、動かない）。
fn limits(resources: &[Resource]) -> Vec<String> {
    let mut found = Vec::new();
    let by: HashMap<&str, &Resource> = resources.iter().map(|r| (r.id.as_str(), r)).collect();
    let typ = |id: &str| by.get(id).map_or("", |r| r.typ);
    let refs = |res: &Resource| {
        let mut ids = Vec::new();
        res.props.deps(&mut ids);
        ids
    };
    let subnets_of = |res: &Resource| -> Vec<String> {
        let mut ids: Vec<String> = Vec::new();
        for id in refs(res) {
            if typ(&id) == "AWS::EC2::Subnet" && !ids.contains(&id) {
                ids.push(id);
            }
        }
        ids
    };
    let zone_of = |subnet: &str| match get(&by[subnet].props, &["AvailabilityZone"]) {
        Some(Val::Zone(i)) => *i,
        other => panic!("{subnet} のゾーンが決まっていない：{other:?}"),
    };
    // リソースが属する VPC：VPC そのもの、`VpcId` の欄、なければ、指しているサブネットの VPC
    let vpc_of = |id: &str| -> Option<String> {
        let res = by.get(id)?;
        if res.typ == "AWS::EC2::VPC" {
            return Some(id.to_string());
        }
        // 関数は、どの VPC にあっても、AWS の入口を通して呼べる
        if res.typ == "AWS::Lambda::Function" {
            return None;
        }
        if let Some(vpc) = id_of(get(&res.props, &["VpcId"])) {
            return Some(vpc.to_string());
        }
        let subnet = subnets_of(res).into_iter().next()?;
        id_of(get(&by[subnet.as_str()].props, &["VpcId"])).map(String::from)
    };

    // 振り分け先（ターゲットグループ）と、それを使うロードバランサー・リスナー
    let mut balancers: HashMap<String, Vec<String>> = HashMap::new();
    let mut listeners: HashMap<String, Vec<String>> = HashMap::new();
    let mut priorities = Vec::new();
    let mut ports = Vec::new();
    for res in resources {
        let (balancer, actions) = match res.typ {
            "AWS::ElasticLoadBalancingV2::Listener" => {
                let lb = id_of(get(&res.props, &["LoadBalancerArn"]));
                ports.push((lb, format!("{:?}", get(&res.props, &["Port"]))));
                (lb, "DefaultActions")
            }
            "AWS::ElasticLoadBalancingV2::ListenerRule" => {
                let listener = id_of(get(&res.props, &["ListenerArn"])).unwrap_or("");
                priorities.push((listener, format!("{:?}", get(&res.props, &["Priority"]))));
                let lb = by
                    .get(listener)
                    .and_then(|l| id_of(get(&l.props, &["LoadBalancerArn"])));
                (lb, "Actions")
            }
            _ => continue,
        };
        for action in items(get(&res.props, &[actions])) {
            if let Some(group) = id_of(get(action, &["TargetGroupArn"])) {
                let lb = balancer.unwrap_or("").to_string();
                let all = balancers.entry(group.to_string()).or_default();
                if !all.contains(&lb) {
                    all.push(lb);
                }
                listeners
                    .entry(group.to_string())
                    .or_default()
                    .push(res.id.clone());
            }
        }
    }
    if let Some(p) = repeated(&priorities) {
        found.push(format!("同じリスナーに、同じ優先度のルールが 2 つ：{p:?}"));
    }
    if let Some(p) = repeated(&ports) {
        found.push(format!(
            "同じロードバランサーに、同じポートのリスナーが 2 つ：{p:?}"
        ));
    }
    for (group, all) in &balancers {
        if all.len() > 1 {
            found.push(format!(
                "ターゲットグループ {group} を、2 つのロードバランサーが使う"
            ));
        }
    }

    let mut mounts = Vec::new();
    let mut holes = Vec::new();
    let mut guarded = Vec::new();
    for res in resources {
        let id = &res.id;
        let p = &res.props;
        // 別々の VPC のものを、一緒には使えない。ステートマシンと権限は、VPC の外から、どの VPC のものも指せる
        let free = [
            "AWS::StepFunctions::StateMachine",
            "AWS::IAM::Policy",
            "AWS::IAM::Role",
        ];
        if !free.contains(&res.typ) {
            let mut vpcs: Vec<String> = refs(res).iter().filter_map(|d| vpc_of(d)).collect();
            vpcs.sort();
            vpcs.dedup();
            if vpcs.len() > 1 {
                found.push(format!("{id} が、別々の VPC のものを指す：{vpcs:?}"));
            }
        }
        // 1 つのリソースが指すサブネットは、ゾーンが重ならない（ロードバランサーなどは、重なると作れない）
        let subnets = subnets_of(res);
        let zones: Vec<usize> = subnets.iter().map(|s| zone_of(s)).collect();
        if repeated(&zones).is_some() {
            found.push(format!(
                "{id} が、同じゾーンのサブネットを 2 つ指す：{subnets:?}"
            ));
        }
        // 置くゾーンを決めているものは、そのゾーンのサブネットを持っている
        let pinned = |group: Option<&str>, zone: Option<&Val>| {
            let (Some(group), Some(Val::Zone(z))) = (group.and_then(|g| by.get(g)), zone) else {
                return None;
            };
            let zones: Vec<usize> = subnets_of(group).iter().map(|s| zone_of(s)).collect();
            (!zones.contains(z))
                .then(|| format!("{id} のゾーン（{z}）に、サブネットがない：{zones:?}"))
        };
        match res.typ {
            "AWS::RDS::DBSubnetGroup" | "AWS::ElasticLoadBalancingV2::LoadBalancer" => {
                if subnets.len() < 2 {
                    found.push(format!("{id} のサブネットが、2 つのゾーンにない"));
                }
            }
            "AWS::RDS::DBInstance" => {
                let cluster = id_of(get(p, &["DBClusterIdentifier"])).and_then(|c| by.get(c));
                let holder = cluster.map_or(p, |c| &c.props);
                let group = id_of(get(holder, &["DBSubnetGroupName"]));
                if group.is_none() {
                    found.push(format!("{id} に、サブネットグループがない"));
                }
                found.extend(pinned(group, get(p, &["AvailabilityZone"])));
            }
            "AWS::ElastiCache::CacheCluster" => {
                let group = id_of(get(p, &["CacheSubnetGroupName"]));
                found.extend(pinned(group, get(p, &["PreferredAvailabilityZone"])));
            }
            "AWS::ElastiCache::ReplicationGroup" => {
                let group = id_of(get(p, &["CacheSubnetGroupName"]));
                for zone in items(get(p, &["PreferredCacheClusterAZs"])) {
                    found.extend(pinned(group, Some(zone)));
                }
            }
            "AWS::OpenSearchService::Domain" => {
                // サブネットの数は、使うゾーンの数と同じ
                let wanted = match get(
                    p,
                    &[
                        "ClusterConfig",
                        "ZoneAwarenessConfig",
                        "AvailabilityZoneCount",
                    ],
                ) {
                    Some(Val::Num(n)) => *n as usize,
                    _ => 1,
                };
                if subnets.len() != wanted {
                    found.push(format!(
                        "{id} のサブネットの数が、ゾーンの数（{wanted}）と違う"
                    ));
                }
            }
            "AWS::EFS::MountTarget" => {
                // マウントターゲットは、1 つのゾーンに 1 つ
                let system = id_of(get(p, &["FileSystemId"])).unwrap_or("");
                mounts.push((system.to_string(), zones.first().copied()));
            }
            "AWS::EC2::SecurityGroupIngress" => {
                let from = get(p, &["SourceSecurityGroupId"]).or(get(p, &["CidrIp"]));
                holes.push((
                    id_of(get(p, &["GroupId"])).map(String::from),
                    format!("{from:?}"),
                    format!("{:?}", get(p, &["FromPort"])),
                ));
            }
            "AWS::WAFv2::WebACLAssociation" => {
                guarded.push(id_of(get(p, &["ResourceArn"])).map(String::from));
            }
            "AWS::ECS::Service" => {
                let groups = items(get(p, &["LoadBalancers"]));
                if groups.len() > 5 {
                    found.push(format!("{id} のターゲットグループが 5 つを超える"));
                }
                for item in groups {
                    // リスナーにつながっていないターゲットグループは、サービスに登録できない
                    let group = id_of(get(item, &["TargetGroupArn"])).unwrap_or("");
                    let waits = res.deps();
                    let ready = listeners
                        .get(group)
                        .is_some_and(|l| l.iter().any(|l| waits.contains(l)));
                    if !ready {
                        found.push(format!("{id} が、{group} のリスナーを待っていない"));
                    }
                }
            }
            "AWS::ECS::TaskDefinition" => {
                let volumes: Vec<Option<Val>> = items(get(p, &["Volumes"]))
                    .iter()
                    .map(|v| get(v, &["Name"]).cloned())
                    .collect();
                if repeated(&volumes.iter().map(|v| format!("{v:?}")).collect::<Vec<_>>()).is_some()
                {
                    found.push(format!("{id} に、同じ名前のボリュームが 2 つ"));
                }
                for container in items(get(p, &["ContainerDefinitions"])) {
                    let points = items(get(container, &["MountPoints"]));
                    let paths: Vec<String> = points
                        .iter()
                        .map(|m| format!("{:?}", get(m, &["ContainerPath"])))
                        .collect();
                    if repeated(&paths).is_some() {
                        found.push(format!("{id} が、同じ場所に 2 つマウントする"));
                    }
                    for point in points {
                        if !volumes.contains(&get(point, &["SourceVolume"]).cloned()) {
                            found.push(format!("{id} のマウントが、ないボリュームを指す"));
                        }
                    }
                    let names: Vec<String> = items(get(container, &["Environment"]))
                        .iter()
                        .map(|e| format!("{:?}", get(e, &["Name"])))
                        .collect();
                    if let Some(name) = repeated(&names) {
                        found.push(format!("{id} に、同じ名前の環境変数が 2 つ：{name}"));
                    }
                }
            }
            "AWS::EC2::Instance" => {
                let keys: Vec<String> = items(get(p, &["Tags"]))
                    .iter()
                    .map(|e| format!("{:?}", get(e, &["Key"])))
                    .collect();
                if let Some(key) = repeated(&keys) {
                    found.push(format!("{id} に、同じ名前のタグが 2 つ：{key}"));
                }
                // 1 つのリソースに付けられるタグは 50 個まで
                if keys.len() > 50 {
                    found.push(format!("{id} のタグが 50 個を超える：{}", keys.len()));
                }
            }
            "AWS::Lambda::Function" => {
                let systems = items(get(p, &["FileSystemConfigs"]));
                if systems.len() > 1 || (!systems.is_empty() && get(p, &["VpcConfig"]).is_none()) {
                    found.push(format!("{id} のファイルシステムは、VPC の中で 1 つだけ"));
                }
            }
            _ => {}
        }
    }
    if let Some(m) = repeated(&mounts) {
        found.push(format!(
            "同じゾーンに、同じファイルシステムのマウントターゲットが 2 つ：{m:?}"
        ));
    }
    if let Some(h) = repeated(&holes) {
        found.push(format!("同じ内向きのルールが 2 つ：{h:?}"));
    }
    if let Some(g) = repeated(&guarded) {
        found.push(format!("同じ相手に、WAF を 2 つ付けている：{g:?}"));
    }
    found
}

/// 線が、コードのどこか（リソース・印・権限の記録）か、お知らせに現れているか。
fn shows(g: &Value, edge: &str) -> (bool, bool) {
    let out = generate(&parse(g));
    let owns = |ids: &Vec<String>| ids.iter().any(|i| i == edge);
    let coded = out.blocks.iter().any(|b| owns(&b.owners))
        || out.marks.iter().any(|m| m.owner == edge)
        || out.permissions.iter().any(|p| p.edge == edge);
    let noticed = out
        .notices
        .iter()
        .any(|n| n.kind == "pending" && owns(&n.ids));
    (coded, noticed)
}

/// すべての線が出るように組んだ、大きな図。部品は種類ごとに 1 つ。
/// 相手を 1 つしか持てないところ（バケットの通知先、Firehose の入力元）と、相手に条件があるところ
/// （AppSync のデータソースにできるのは Aurora だけ）は、部品を増やして分ける。
/// 箱に入る部品は箱の中に、もう 1 つの関数（`lambda-2`）だけは箱の外に置く。`alt` でないほうは、外への出口
/// （NAT ゲートウェイ）のあるプライベートのサブネット。`alt` は、パブリックのサブネット（NAT ゲートウェイは、出ない場所に置く）。
fn all_lines(spec: &Spec, alt: bool) -> Value {
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    let mut edges = Vec::new();
    let pairs = spec.pairs();
    let mut place = |kind, n: usize| {
        let top = count.entry(kind).or_default();
        *top = (*top).max(n);
        format!("{kind}-{n}")
    };
    for (i, (a, z)) in pairs.iter().copied().enumerate() {
        let (source, target) = match (a, z) {
            // バケットの通知先は 1 つだけ
            ("s3", "sqs") => (place(a, 2), place(z, 1)),
            ("s3", "sns") => (place(a, 3), place(z, 1)),
            // 入力元が Kinesis の Firehose は、ほかから送れない
            ("kinesis", "firehose") => (place(a, 1), place(z, 2)),
            // データソースにできるのは、Data API のある Aurora だけ
            ("appsync", "rds") => (place(a, 1), place(z, 2)),
            _ => (place(a, 1), place(z, 1)),
        };
        let access = match (alt, i % 3) {
            (true, 1) => Some("read"),
            (true, 2) => Some("write"),
            _ => None,
        };
        edges.push(edge(i + 1, &source, &target, access));
        if (a, z) == ("firehose", "s3") {
            edges.push(edge(1000, "firehose-2", "s3-1", None));
        }
    }
    let mut nodes = Vec::new();
    for (kind, top) in &count {
        for n in 1..=*top {
            let over = match (alt, *kind) {
                // 出ない部品にすると線も出ないので、これらは「出る」ほうの値にする
                (_, "bedrock") => variants(kind)[usize::from(alt)].clone(),
                (_, "rds") if n == 2 => variants(kind)[2].clone(),
                (true, "route53") => variants(kind)[1].clone(),
                (true, "eventbridge") => json!({}),
                (true, _) => variants(kind).first().cloned().unwrap_or(json!({})),
                _ => json!({}),
            };
            nodes.push(spec.node(kind, n, &over));
        }
    }
    // 箱の外の関数と、箱の中の関数との行き来
    nodes.push(spec.node("lambda", 2, &json!({})));
    edges.push(edge(2000, "lambda-2", "lambda-1", None));
    edges.push(edge(2001, "lambda-1", "lambda-2", None));
    let g = graph("", nodes, edges);
    let (lang, nat, home) = if alt {
        ("en", "subnet-2", "subnet-1")
    } else {
        ("ja", "subnet-1", "subnet-2")
    };
    let inside = |node: &Value| node["id"] != "lambda-2";
    nest(spec, &g, lang, Some(nat), home, Shape::Full, &inside)
}

/// 線 1 本ずつの小さな図（名前と図）。項目の違い、読むだけ・書くだけ、英語も混ぜる。
fn single_lines(spec: &Spec) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    for (a, z) in spec.pairs() {
        let same = a == z;
        let ids = |n: usize| (format!("{a}-1"), format!("{z}-{n}"));
        let mut push = |tag: String,
                        src: &Value,
                        dst: &Value,
                        access: Option<&str>,
                        lang: &str,
                        full: bool| {
            let (source, target) = ids(if same { 2 } else { 1 });
            let mut nodes = vec![
                spec.node(a, 1, src),
                spec.node(z, if same { 2 } else { 1 }, dst),
            ];
            let mut edges = vec![edge(1, &source, &target, access)];
            if full {
                // 単独では出ない部品に、出るための相手を足す
                for (kind, id) in [(a, &source), (z, &target)] {
                    let needs = match kind {
                        "firehose" | "cloudfront" => Some("s3"),
                        // 振り分け先のないロードバランサーは出ない
                        "alb" => Some("lambda"),
                        _ => None,
                    };
                    if let Some(extra) = needs
                        && !(kind == a && z == extra)
                    {
                        nodes.push(spec.node(extra, 9, &json!({})));
                        edges.push(edge(edges.len() + 1, id, &format!("{extra}-9"), None));
                    }
                }
            }
            out.push((format!("{a}_{z}_{tag}"), graph(lang, nodes, edges)));
        };
        let none = json!({});
        push("default".into(), &none, &none, None, "ja", false);
        push("full_en".into(), &none, &none, None, "en", true);
        push("read".into(), &none, &none, Some("read"), "ja", true);
        push("write".into(), &none, &none, Some("write"), "en", true);
        for (i, v) in variants(a).iter().enumerate() {
            push(format!("src{i}"), v, &none, None, "ja", true);
        }
        for (i, v) in variants(z).iter().enumerate() {
            push(format!("dst{i}"), &none, v, None, "en", true);
        }
        if let (Some(v), Some(u)) = (variants(a).first(), variants(z).first()) {
            push("both".into(), v, u, None, "ja", true);
        }
        // 自分への線
        if same {
            let g = graph(
                "ja",
                vec![spec.node(a, 1, &none)],
                vec![edge(1, &format!("{a}-1"), &format!("{a}-1"), None)],
            );
            out.push((format!("{a}_{z}_self"), g));
        }
    }
    // 箱に入る部品のある図は、箱に入れたものも作る。
    // 箱のない図（上で作ったもの）では、VPC の中でしか動かない部品は出ない
    let mut nested = Vec::new();
    for (name, g) in &out {
        let nodes = g["nodes"].as_array().unwrap();
        if !nodes.iter().any(|n| nests(kind_of(n))) {
            continue;
        }
        let lang = g["lang"].as_str().unwrap();
        let all = |_: &Value| true;
        let Some(base) = name.strip_suffix("_full_en") else {
            // 項目の違いは、条件のそろった箱（出口のあるプライベート）で確かめる
            if !name.ends_with("_self") {
                let g = nest(
                    spec,
                    g,
                    lang,
                    Some("subnet-1"),
                    "subnet-2",
                    Shape::Full,
                    &all,
                );
                nested.push((format!("{name}_in"), g));
            }
            continue;
        };
        // 条件のそろった箱：出口のあるプライベート、出口のないプライベート、パブリック
        let (nat, private, public) = (Some("subnet-1"), "subnet-2", "subnet-1");
        for (tag, lang, nat, home) in [
            ("in_nat", "ja", nat, private),
            ("in_private", "en", None, private),
            ("in_public", "ja", Some("subnet-2"), public),
        ] {
            let g = nest(spec, g, lang, nat, home, Shape::Full, &all);
            nested.push((format!("{base}_{tag}"), g));
        }
        // 条件のそろわない箱：サブネットが 1 つずつしかない、VPC にじかに置いた
        for (tag, lang, home, shape) in [
            ("one_zone", "ja", private, Shape::OneZone),
            ("one_zone_public", "en", public, Shape::OneZone),
            ("direct", "en", private, Shape::Direct),
        ] {
            let g = nest(spec, g, lang, nat, home, shape, &all);
            nested.push((format!("{base}_{tag}"), g));
        }
        // 線の両端が箱に入るとき：片方だけを入れた、別々の VPC に入れた
        let e = &g["edges"][0];
        let ends = |id: &Value| nodes.iter().any(|n| &n["id"] == id && nests(kind_of(n)));
        if ends(&e["source"]) && ends(&e["target"]) && e["source"] != e["target"] {
            let other = |node: &Value| node["id"] != e["target"];
            let g1 = nest(spec, g, "ja", nat, private, Shape::Full, &other);
            nested.push((format!("{base}_src_in"), g1));
            let other = |node: &Value| node["id"] != e["source"];
            let g2 = nest(spec, g, "en", nat, private, Shape::Full, &other);
            nested.push((format!("{base}_dst_in"), g2));
            let g3 = nest(spec, g, "ja", nat, private, Shape::Split, &all);
            nested.push((format!("{base}_other_vpc"), g3));
        }
    }
    out.extend(nested);
    out
}

/// 種を固定した乱数（xorshift）。
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

/// 乱数の図。対応済みの部品に、未対応の部品と図の外のものも少し混ぜる。
/// 線は `TARGETS` にあるものだけ（重複、自分への線、同じ種類の相手が複数、を含む）。
fn random_graph(spec: &Spec, seed: u64) -> Value {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let kinds: Vec<&'static str> = KINDS.iter().copied().filter(|k| supported(k)).collect();
    let others = ["user", "device", "external", "note"];
    let mut nodes = Vec::new();
    let mut placed: Vec<(String, &str)> = Vec::new();
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    let mut place = |kind: &'static str, over: &Value, parent: Option<&str>| {
        let n = count.entry(kind).or_default();
        *n += 1;
        let node = spec.node(kind, *n, over);
        let id = format!("{kind}-{n}");
        nodes.push(match parent {
            Some(parent) => boxed(node, parent),
            None => node,
        });
        placed.push((id.clone(), kind));
        id
    };
    let pick = |rng: &mut Rng, kind: &str, percent: usize| {
        let choices = variants(kind);
        if !choices.is_empty() && rng.chance(percent) {
            choices[rng.below(choices.len())].clone()
        } else {
            json!({})
        }
    };
    // 箱。6 割の図に、VPC を 1〜2 個。サブネットは 0〜4 個（項目は初期値が多いので、CIDR がよく重なる）
    let mut subnets: Vec<String> = Vec::new();
    let mut vpcs: Vec<String> = Vec::new();
    if rng.chance(60) {
        for _ in 0..1 + rng.below(2) {
            let vpc = place("vpc", &pick(&mut rng, "vpc", 25), None);
            for _ in 0..rng.below(5) {
                let over = pick(&mut rng, "subnet", 70);
                subnets.push(place("subnet", &over, Some(&vpc)));
            }
            vpcs.push(vpc);
        }
        // VPC の外に置かれたサブネット
        if rng.chance(10) {
            subnets.push(place("subnet", &json!({}), None));
        }
        // NAT ゲートウェイは、どの種類のサブネットにも、箱の外にも置かれる
        for _ in 0..rng.below(3) {
            let home = (!subnets.is_empty() && rng.chance(90))
                .then(|| subnets[rng.below(subnets.len())].clone());
            place("natgw", &json!({}), home.as_deref());
        }
    }
    // 部品の少ない図は、種類を絞って、同じ種類が重なりやすくする
    let kinds: Vec<&'static str> = kinds
        .into_iter()
        .filter(|k| !["vpc", "subnet", "natgw"].contains(k))
        .collect();
    let narrow = rng.chance(40);
    let pool: Vec<&str> = if narrow {
        (0..5).map(|_| kinds[rng.below(kinds.len())]).collect()
    } else {
        kinds.clone()
    };
    for _ in 0..2 + rng.below(16) {
        let kind = if rng.chance(8) {
            others[rng.below(others.len())]
        } else {
            pool[rng.below(pool.len())]
        };
        let over = pick(&mut rng, kind, 45);
        // 箱に入る部品は、半分をサブネットに入れる。VPC にじかに置いたものと、図にない箱を指すものも混ぜる
        // 箱の外・サブネットが 1 つだけ・別々の VPC、といった条件のそろわない置き方も、ここから出てくる
        let parent = if !nests(kind) {
            None
        } else if !subnets.is_empty() && rng.chance(65) {
            Some(subnets[rng.below(subnets.len())].clone())
        } else if !vpcs.is_empty() && rng.chance(10) {
            Some(vpcs[rng.below(vpcs.len())].clone())
        } else if rng.chance(5) {
            Some("subnet-99".to_string())
        } else {
            None
        };
        place(kind, &over, parent.as_deref());
    }
    for node in nodes.iter_mut() {
        if rng.chance(15) {
            node["title"] = json!("");
        }
    }
    let mut edges: Vec<Value> = Vec::new();
    let wanted = rng.below(placed.len() * 3 + 1);
    for _ in 0..wanted * 6 {
        if edges.len() >= wanted {
            break;
        }
        let (a, z) = (
            &placed[rng.below(placed.len())],
            &placed[rng.below(placed.len())],
        );
        if !spec.goes(a.1, z.1) {
            continue;
        }
        let access = [None, None, Some("read"), Some("write"), Some("both")][rng.below(5)];
        edges.push(edge(edges.len() + 1, &a.0, &z.0, access));
        // 同じ向きの重複
        if rng.chance(8) {
            edges.push(edge(edges.len() + 1, &a.0, &z.0, None));
        }
    }
    graph(if rng.chance(50) { "en" } else { "ja" }, nodes, edges)
}

const RANDOM: u64 = 400;

/// 図には描けるが、コードにはできない線。条件がそろっていても、お知らせにだけ出る。
const NEVER: [(&str, &str); 7] = [
    // App Runner の独自ドメインは、CloudFormation では設定できない
    ("route53", "apprunner"),
    // WAF は、HTTP API には付けられない
    ("waf", "apigw"),
    // ロードバランサーでの認証は、HTTPS のリスナーでしか使えない（証明書が、図からは決まらない）
    ("alb", "cognito"),
    // AppSync は、VPC の中の OpenSearch をデータソースにできない
    ("appsync", "opensearch"),
    // App Runner は箱に入らないので、VPC の中の相手には届かない（VPC コネクタは出していない）
    ("apprunner", "rds"),
    ("apprunner", "elasticache"),
    ("apprunner", "opensearch"),
];

/// 図に置ける部品（`targets.json` の `fields` と同じ並び）。
const KINDS: [&str; 33] = [
    "lambda",
    "dynamodb",
    "s3",
    "user",
    "device",
    "external",
    "note",
    "cloudfront",
    "apigw",
    "alb",
    "ecs",
    "rds",
    "sqs",
    "sns",
    "eventbridge",
    "route53",
    "appsync",
    "waf",
    "cognito",
    "stepfunctions",
    "ec2",
    "apprunner",
    "elasticache",
    "opensearch",
    "efs",
    "kinesis",
    "firehose",
    "ses",
    "secrets",
    "bedrock",
    "natgw",
    "vpc",
    "subnet",
];

fn report(name: &str, g: &Value) -> Option<String> {
    let found = problems(g);
    (!found.is_empty()).then(|| format!("{name}：{}\n{g}", found.join(" / ")))
}

#[test]
fn 引ける線の一覧は_対応済みの部品どうしで_117_本() {
    // 箱（vpc・subnet）と natgw は対応済みだが、コードになる線を持たない（natgw → external だけ）
    let spec = spec();
    assert_eq!(spec.pairs().len(), 117);
    let kinds: HashSet<&str> = spec
        .fields
        .keys()
        .map(String::as_str)
        .filter(|k| supported(k))
        .collect();
    // 図に置ける AWS の部品は、すべて対応済み（残りは、コードにならない user・device・external・note）
    assert_eq!(kinds.len(), 29);
    assert_eq!(spec.fields.len() - kinds.len(), 4);
    // 乱数の図が使う一覧が、写しと合っている
    let mut listed: Vec<&str> = KINDS.to_vec();
    listed.sort_unstable();
    let mut fields: Vec<&str> = spec.fields.keys().map(String::as_str).collect();
    fields.sort_unstable();
    assert_eq!(listed, fields);
}

#[test]
fn すべての線を引いた図は_参照が実在し_待ちあいも重複もない() {
    let spec = spec();
    for alt in [false, true] {
        let g = all_lines(&spec, alt);
        assert_eq!(report("all_lines", &g), None);
    }
}

#[test]
fn すべての線を引いた図では_どの線もコードに現れる() {
    let spec = spec();
    let g = all_lines(&spec, false);
    // 図には描けるが、コードにはできない線（お知らせに出る）
    let never = NEVER;
    let kind = |id: &str| id.split('-').next().unwrap().to_string();
    for e in g["edges"].as_array().unwrap() {
        let (id, a, z) = (
            e["id"].as_str().unwrap(),
            kind(e["source"].as_str().unwrap()),
            kind(e["target"].as_str().unwrap()),
        );
        let (coded, noticed) = shows(&g, id);
        if never.contains(&(a.as_str(), z.as_str())) {
            assert!(!coded && noticed, "{a} → {z} は、お知らせにだけ出るはず");
        } else {
            assert!(coded, "{a} → {z}（{id}）がコードに出ていない");
        }
    }
}

#[test]
fn 線_1_本ずつの図は_どれも_参照が実在し_待ちあいも重複もない() {
    let spec = spec();
    let graphs = single_lines(&spec);
    assert!(graphs.len() > 400, "{}", graphs.len());
    let bad: Vec<String> = graphs
        .iter()
        .filter_map(|(name, g)| report(name, g))
        .collect();
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
}

#[test]
fn 線_1_本だけの図では_線がコードかお知らせのどちらかに現れる() {
    let spec = spec();
    for (name, g) in single_lines(&spec) {
        let (coded, noticed) = shows(&g, "e1");
        assert!(
            coded || noticed,
            "{name}：線が、コードにもお知らせにも出ていない\n{g}"
        );
    }
}

#[test]
fn 乱数の図は_どれも_参照が実在し_待ちあいも重複もない() {
    let spec = spec();
    let bad: Vec<String> = (1..=RANDOM)
        .filter_map(|seed| report(&format!("seed {seed}"), &random_graph(&spec, seed)))
        .collect();
    assert!(bad.is_empty(), "{} 個\n{}", bad.len(), bad.join("\n\n"));
}

/// テンプレートを書き出して cfn-lint に通し、指摘（コードと件数）を返す。
fn lint(dir: &str, graphs: &[(String, Value)]) -> BTreeMap<String, usize> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/combos")
        .join(dir);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut files = Vec::new();
    for (name, g) in graphs {
        // 再現できるように、図も置く
        std::fs::write(root.join(format!("{name}.json")), g.to_string()).unwrap();
        let code = generate(&parse(g)).code;
        if code.is_empty() {
            continue;
        }
        let path = root.join(format!("{name}.yaml"));
        std::fs::write(&path, format!("{code}\n")).unwrap();
        files.push(path);
    }
    let mut found: BTreeMap<String, usize> = BTreeMap::new();
    for batch in files.chunks(80) {
        let run = Command::new("uvx").arg("cfn-lint").args(batch).output();
        let run = run.expect("uvx cfn-lint を実行できません");
        let text = String::from_utf8_lossy(&run.stdout).to_string()
            + &String::from_utf8_lossy(&run.stderr);
        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let code = line.split(' ').next().unwrap_or("");
            let is_code = code.len() == 5
                && code.starts_with(['E', 'W', 'I'])
                && code[1..].chars().all(|c| c.is_ascii_digit());
            if is_code {
                *found.entry(code.to_string()).or_default() += 1;
                if code != "W3697" {
                    eprintln!("{line}\n  {}", lines.get(i + 1).unwrap_or(&""));
                }
            }
        }
    }
    eprintln!("{dir}：テンプレート {} 個、指摘 {found:?}", files.len());
    found
}

/// App Runner がメンテナンスモード、という警告。消せないので数えない。
fn unexpected(found: &BTreeMap<String, usize>) -> Vec<&String> {
    found.keys().filter(|code| *code != "W3697").collect()
}

#[test]
#[ignore = "cfn-lint を使うので遅い"]
fn cfn_lint_すべての線を引いた図は_指摘が_0_件() {
    let spec = spec();
    let graphs = vec![
        ("all_lines".to_string(), all_lines(&spec, false)),
        ("all_lines_alt".to_string(), all_lines(&spec, true)),
    ];
    for (name, g) in &graphs {
        let built = build::build(&parse(g));
        let (nodes, edges) = (
            g["nodes"].as_array().unwrap().len(),
            g["edges"].as_array().unwrap().len(),
        );
        eprintln!(
            "{name}：部品 {nodes}、線 {edges}、リソース {}",
            built.resources.len()
        );
    }
    assert!(unexpected(&lint("all", &graphs)).is_empty());
}

#[test]
#[ignore = "cfn-lint を使うので遅い"]
fn cfn_lint_線_1_本ずつの図は_指摘が_0_件() {
    assert!(unexpected(&lint("line", &single_lines(&spec()))).is_empty());
}

#[test]
#[ignore = "cfn-lint を使うので遅い"]
fn cfn_lint_乱数の図は_指摘が_0_件() {
    let spec = spec();
    let graphs: Vec<(String, Value)> = (1..=RANDOM)
        .map(|seed| (format!("seed{seed:03}"), random_graph(&spec, seed)))
        .collect();
    assert!(unexpected(&lint("random", &graphs)).is_empty());
}

// ── CDK と Terraform ──

fn combos_dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/combos")
        .join(name)
}

/// すべての線を引いた図と、乱数の図。
fn wide_and_random(spec: &Spec) -> Vec<(String, Value)> {
    let mut graphs = vec![
        ("all_lines".to_string(), all_lines(spec, false)),
        ("all_lines_alt".to_string(), all_lines(spec, true)),
    ];
    graphs.extend((1..=RANDOM).map(|seed| (format!("seed{seed:03}"), random_graph(spec, seed))));
    graphs
}

#[test]
fn 出すリソースの種類は_どれも形の表にある() {
    // 表（data/shapes.json）は apps/web/scripts/shapes.mjs で作る。種類を足したら、そちらにも足す
    let spec = spec();
    let mut missing = std::collections::BTreeSet::new();
    let mut graphs = wide_and_random(&spec);
    graphs.extend(single_lines(&spec));
    for (_, g) in &graphs {
        for r in build::build(&parse(g)).resources {
            if !engine::shape::known(r.typ) {
                missing.insert(r.typ);
            }
        }
    }
    assert!(missing.is_empty(), "形の表にない種類：{missing:?}");
}

#[test]
#[ignore = "CDK を使うので遅い"]
fn cdk_すべての線と乱数の図は_型が通り_合成すると_cloudformation_と同じ中身になる() {
    let bad = formats::cdk(&combos_dir("cdk-wide"), &wide_and_random(&spec()));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
#[ignore = "CDK を使うので遅い"]
fn cdk_線_1_本ずつの図は_型が通り_合成すると_cloudformation_と同じ中身になる() {
    let bad = formats::cdk(&combos_dir("cdk-line"), &single_lines(&spec()));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
#[ignore = "Terraform を使うので遅い"]
fn terraform_すべての線と乱数の図は_validate_を通る() {
    let bad = formats::terraform(&combos_dir("tf-wide"), &wide_and_random(&spec()));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
#[ignore = "Terraform を使うので遅い"]
fn terraform_線_1_本ずつの図は_validate_を通る() {
    let bad = formats::terraform(&combos_dir("tf-line"), &single_lines(&spec()));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

// ── 部品の接ぎ目。結合のときに見つかった不具合を、1 つずつ確かめる ──

fn out_of(g: &Value) -> engine::model::Output {
    assert_eq!(problems(g), Vec::<String>::new());
    generate(&parse(g))
}

/// 論理 ID `id` のリソースの行。
fn block(out: &engine::model::Output, id: &str) -> String {
    let b = out.blocks.iter().find(|b| b.id == id);
    let b = b.unwrap_or_else(|| panic!("{id} がない"));
    let lines: Vec<&str> = out.code.lines().collect();
    lines[b.start..b.end].join("\n")
}

fn count(out: &engine::model::Output, typ: &str) -> usize {
    out.blocks.iter().filter(|b| b.typ == typ).count()
}

/// 線 `edge` についての「出ない」お知らせ。
fn pending<'a>(out: &'a engine::model::Output, edge: &str) -> Option<&'a str> {
    let mut all = out.notices.iter().filter(|n| n.kind == "pending");
    all.find(|n| n.ids.iter().any(|i| i == edge))
        .map(|n| n.text.as_str())
}

/// 種類と番号（`sqs-1` など）から部品を、`a>z` の並びから線を作る。
fn draw(spec: &Spec, nodes: &[(&str, Value)], lines: &[&str]) -> Value {
    let nodes = nodes.iter().map(|(id, over)| {
        let (kind, n) = id.split_once('-').unwrap();
        spec.node(kind, n.parse().unwrap(), over)
    });
    let edges = lines.iter().enumerate().map(|(i, line)| {
        let (a, z) = line.split_once('>').unwrap();
        edge(i + 1, a, z, None)
    });
    graph("ja", nodes.collect(), edges.collect())
}

#[test]
fn 同じキューへの許可は_1_つのポリシーにまとまる() {
    let spec = spec();
    let none = json!({});
    let nodes = [
        ("s3-1", none.clone()),
        ("s3-2", none.clone()),
        ("sns-1", none.clone()),
        ("sns-2", none.clone()),
        ("sqs-1", none),
    ];
    let out = out_of(&draw(
        &spec,
        &nodes,
        &["s3-1>sqs-1", "sns-1>sqs-1", "s3-2>sqs-1", "sns-2>sqs-1"],
    ));
    assert_eq!(count(&out, "AWS::SQS::QueuePolicy"), 1);
    let policy = block(&out, "Queue1Policy");
    // バケットからの許可は中身が同じなので 1 つ、トピックからの許可はトピックごと
    assert_eq!(policy.matches("Service: s3.amazonaws.com").count(), 1);
    assert_eq!(policy.matches("Service: sns.amazonaws.com").count(), 2);
    assert!(policy.contains("\"aws:SourceArn\": !Ref Topic1"));
    assert!(policy.contains("\"aws:SourceArn\": !Ref Topic2"));
    // 通知の設定も購読も、同じポリシーを待つ
    for id in [
        "Bucket1",
        "Bucket2",
        "Topic1ToQueue1Subscription",
        "Topic2ToQueue1Subscription",
    ] {
        assert!(block(&out, id).contains("      - Queue1Policy"), "{id}");
    }
    // どの線も、ポリシーの持ち主で、権限の記録がある
    let owners = &out
        .blocks
        .iter()
        .find(|b| b.id == "Queue1Policy")
        .unwrap()
        .owners;
    assert_eq!(owners, &["sqs-1", "e1", "e2", "e3", "e4"]);
    for e in ["e1", "e2", "e3", "e4"] {
        let p = out.permissions.iter().find(|p| p.edge == e).unwrap();
        assert_eq!(p.resource, "Queue1Policy");
        assert!(out.marks.iter().any(|m| m.owner == e), "{e}");
    }
}

#[test]
fn 同じバケットへの許可は_1_つのポリシーにまとまる() {
    let spec = spec();
    let none = json!({});
    let nodes = [
        ("cloudfront-1", none.clone()),
        ("cloudfront-2", none.clone()),
        ("ses-1", none.clone()),
        ("firehose-1", none.clone()),
        ("s3-1", none),
    ];
    let lines = [
        "cloudfront-1>s3-1",
        "ses-1>s3-1",
        "cloudfront-2>s3-1",
        "firehose-1>s3-1",
    ];
    let out = out_of(&draw(&spec, &nodes, &lines));
    assert_eq!(count(&out, "AWS::S3::BucketPolicy"), 1);
    let policy = block(&out, "Bucket1Policy");
    assert!(policy.contains("distribution/${Distribution1}"));
    assert!(policy.contains("distribution/${Distribution2}"));
    assert!(policy.contains("Service: ses.amazonaws.com"));
    // Firehose は自分のロールで書くので、バケットポリシーには入らない
    assert!(!policy.contains("firehose"));
    assert!(block(&out, "Identity1Rule").contains("      - Bucket1Policy"));
}

#[test]
fn 出ない部品への線は_存在しないリソースを指さない() {
    let spec = spec();
    let none = json!({});
    // 配信先のない Firehose、配信元のない CloudFront、モデルが空の Bedrock、スケジュール
    let nodes = [
        ("sns-1", none.clone()),
        ("eventbridge-1", none.clone()),
        ("kinesis-1", none.clone()),
        ("lambda-1", none.clone()),
        ("stepfunctions-1", none.clone()),
        ("s3-1", none.clone()),
        ("route53-1", none.clone()),
        ("waf-1", none.clone()),
        ("firehose-1", none.clone()),
        ("cloudfront-1", none.clone()),
        ("bedrock-1", none),
        ("eventbridge-2", json!({"kind": "スケジュール"})),
    ];
    let lines = [
        "sns-1>firehose-1",
        "eventbridge-1>firehose-1",
        "kinesis-1>firehose-1",
        "lambda-1>firehose-1",
        "route53-1>cloudfront-1",
        "waf-1>cloudfront-1",
        "lambda-1>bedrock-1",
        "stepfunctions-1>bedrock-1",
        "lambda-1>eventbridge-2",
        "stepfunctions-1>eventbridge-2",
        "s3-1>eventbridge-2",
    ];
    let out = out_of(&draw(&spec, &nodes, &lines));
    for id in ["DeliveryStream1", "Distribution1", "Model1", "Bus2"] {
        assert!(!out.code.contains(id), "{id}");
    }
    // どの線も、理由のお知らせに入っている
    for i in 1..=lines.len() {
        assert!(pending(&out, &format!("e{i}")).is_some(), "e{i}");
    }
    assert!(pending(&out, "e10").unwrap().contains("スケジュール"));
    // 線から出るものは、何もない
    assert!(out.permissions.is_empty());
    let from_line = |owner: &String| owner.starts_with('e') && !owner.contains('-');
    assert!(out.blocks.iter().all(|b| !b.owners.iter().any(from_line)));
}

#[test]
fn 入力元が_kinesis_の_firehose_へは_トピックからもルールからも送らない() {
    let spec = spec();
    let none = json!({});
    let nodes = [
        ("kinesis-1", none.clone()),
        ("sns-1", none.clone()),
        ("eventbridge-1", none.clone()),
        ("firehose-1", none.clone()),
        ("s3-1", none),
    ];
    let lines = [
        "kinesis-1>firehose-1",
        "firehose-1>s3-1",
        "sns-1>firehose-1",
        "eventbridge-1>firehose-1",
    ];
    let out = out_of(&draw(&spec, &nodes, &lines));
    assert!(block(&out, "DeliveryStream1").contains("KinesisStreamAsSource"));
    assert_eq!(count(&out, "AWS::SNS::Subscription"), 0);
    assert_eq!(count(&out, "AWS::Events::Rule"), 0);
    assert!(!out.code.contains("firehose:PutRecord"));
    for e in ["e3", "e4"] {
        assert!(pending(&out, e).unwrap().contains("Kinesis"), "{e}");
    }
}

#[test]
fn バケットの通知先は_最初の_1_つだけにする() {
    let spec = spec();
    let none = json!({});
    let nodes = [
        ("s3-1", none.clone()),
        ("sqs-1", json!({"fifo": true})),
        ("lambda-1", none.clone()),
        ("sns-1", none.clone()),
        ("sqs-2", none.clone()),
        ("eventbridge-1", none),
    ];
    let lines = [
        "s3-1>sqs-1",
        "s3-1>lambda-1",
        "s3-1>sns-1",
        "s3-1>sqs-2",
        "s3-1>eventbridge-1",
    ];
    let out = out_of(&draw(&spec, &nodes, &lines));
    let bucket = block(&out, "Bucket1");
    // 同じイベントの通知先を 2 つ書くと、S3 が設定を受けつけない
    assert_eq!(bucket.matches("Event: s3:ObjectCreated:*").count(), 1);
    assert!(bucket.contains("Function: !GetAtt Function1.Arn"));
    // EventBridge へ送る設定は、通知先とは別なので出る
    assert!(bucket.contains("EventBridgeEnabled: true"));
    assert!(pending(&out, "e1").unwrap().contains("FIFO のキュー"));
    for e in ["e3", "e4"] {
        assert!(pending(&out, e).unwrap().contains("1 つだけ"), "{e}");
    }
    assert!(pending(&out, "e2").is_none() && pending(&out, "e5").is_none());
    // 出なかった線の許可は、相手の側にも残らない
    assert_eq!(count(&out, "AWS::SQS::QueuePolicy"), 0);
    assert_eq!(count(&out, "AWS::SNS::TopicPolicy"), 0);
}

#[test]
fn 同じ相手に付ける_waf_は_最初の_1_つだけにする() {
    let spec = spec();
    let none = json!({});
    let nodes = [
        ("waf-1", none.clone()),
        ("waf-2", none.clone()),
        ("appsync-1", none.clone()),
        ("cloudfront-1", none.clone()),
        ("s3-1", none),
    ];
    let lines = [
        "waf-1>appsync-1",
        "waf-2>appsync-1",
        "waf-2>cloudfront-1",
        "waf-1>cloudfront-1",
        "cloudfront-1>s3-1",
    ];
    let out = out_of(&draw(&spec, &nodes, &lines));
    assert_eq!(count(&out, "AWS::WAFv2::WebACLAssociation"), 1);
    assert!(
        block(&out, "WebAcl1ToGraphqlApi1Association").contains("WebACLArn: !GetAtt WebAcl1.Arn")
    );
    assert!(block(&out, "Distribution1").contains("WebACLId: !GetAtt WebAcl2.Arn"));
    // 付けた相手に合わせたスコープになり、付かなかったぶんの ACL は増えない
    assert!(block(&out, "WebAcl1").contains("Scope: REGIONAL"));
    assert!(block(&out, "WebAcl2").contains("Scope: CLOUDFRONT"));
    assert_eq!(count(&out, "AWS::WAFv2::WebACL"), 2);
    for e in ["e2", "e4"] {
        assert!(pending(&out, e).unwrap().contains("1 つだけ"), "{e}");
    }
}

#[test]
fn 同じドメインの_ses_は_先に置いたものだけを出す() {
    let spec = spec();
    let nodes = [
        ("ses-1", json!({"domain": "mail.hozo.test"})),
        ("ses-2", json!({"domain": "Mail.Hozo.Test"})),
        ("lambda-1", json!({})),
        ("sns-1", json!({"fifo": true})),
    ];
    let lines = ["lambda-1>ses-2", "ses-2>lambda-1", "ses-1>sns-1"];
    let out = out_of(&draw(&spec, &nodes, &lines));
    assert_eq!(count(&out, "AWS::SES::EmailIdentity"), 1);
    assert!(!out.code.contains("Identity2"));
    let n = out.notices.iter().find(|n| n.ids[0] == "ses-2").unwrap();
    assert_eq!(
        (n.kind, n.ids.as_slice()),
        (
            "pending",
            &["ses-2".to_string(), "e1".into(), "e2".into()][..]
        )
    );
    assert!(n.text.contains("同じドメイン"));
    // FIFO のトピックへは、SES から発行できない
    assert!(pending(&out, "e3").unwrap().contains("FIFO"));
    assert_eq!(count(&out, "AWS::SNS::TopicPolicy"), 0);
    assert_eq!(count(&out, "AWS::SES::ReceiptRule"), 0);
}

#[test]
fn 同じドメインのゾーンが同じ相手を指すとき_名前は_1_回だけ割り当てる() {
    let spec = spec();
    let none = json!({});
    let nodes = [
        ("route53-1", none.clone()),
        ("route53-2", none.clone()),
        ("apigw-1", none.clone()),
        ("appsync-1", none),
    ];
    let lines = [
        "route53-1>apigw-1",
        "route53-2>apigw-1",
        "route53-2>appsync-1",
        "route53-1>appsync-1",
    ];
    let out = out_of(&draw(&spec, &nodes, &lines));
    assert_eq!(count(&out, "AWS::ApiGatewayV2::DomainName"), 1);
    assert_eq!(count(&out, "AWS::AppSync::DomainName"), 1);
    assert!(out.blocks.iter().any(|b| b.id == "Zone1ToApi1Domain"));
    assert!(
        out.blocks
            .iter()
            .any(|b| b.id == "Zone2ToGraphqlApi1Domain")
    );
    for e in ["e2", "e4"] {
        assert!(pending(&out, e).unwrap().contains("同じドメイン"), "{e}");
    }
}

#[test]
fn 参照と重複の検査は_壊れたテンプレートを見つける() {
    use engine::ir::{Group, Resource, att, list, map, r, sub};
    let props = map(vec![
        ("A", r("Param1")),
        ("B", r("AWS::Region")),
        ("C", att("Missing1", "Arn")),
        (
            "D",
            list(vec![sub("${Queue1.Arn}/${AWS::AccountId}/${Missing2}")]),
        ),
    ]);
    let queue = Resource::new("Queue1", "AWS::SQS::Queue", Group::Part, "sqs-1", "", props);
    let built = build::Built {
        params: vec![("Param1".to_string(), map(vec![]))],
        resources: vec![queue.clone().after(vec!["Missing3".to_string()]), queue],
        ..Default::default()
    };
    assert_eq!(
        build::dangling(&built)[..3],
        [
            "Queue1 → Missing3",
            "Queue1 → Missing1",
            "Queue1 → Missing2"
        ]
    );
    assert_eq!(build::duplicates(&built), ["Queue1"]);
    // 自分を待つものは、待ちあいとして見つかる
    assert_eq!(
        build::cycle(&built.resources[..1]),
        Some("Queue1".to_string())
    );
}

#[test]
fn 乱数の図でも_線は黙って消えない() {
    let spec = spec();
    let mut bad = Vec::new();
    for seed in 1..=RANDOM {
        let g = random_graph(&spec, seed);
        let graph = parse(&g);
        let out = generate(&graph);
        let kind = |id: &str| {
            graph
                .nodes
                .iter()
                .find(|n| n.id == id)
                .map(|n| n.kind.as_str())
        };
        let mut seen = HashSet::new();
        for e in &graph.edges {
            let (Some(a), Some(z)) = (kind(&e.source), kind(&e.target)) else {
                continue;
            };
            // 両端が対応済みの線だけ。同じ向きの重複は、最初の 1 本にまとまる
            if !supported(a) || !supported(z) || !seen.insert((&e.source, &e.target)) {
                continue;
            }
            let owns = |ids: &Vec<String>| ids.contains(&e.id);
            let shown = out.blocks.iter().any(|b| owns(&b.owners))
                || out.marks.iter().any(|m| m.owner == e.id)
                || out.permissions.iter().any(|p| p.edge == e.id)
                || out.notices.iter().any(|n| owns(&n.ids));
            if !shown {
                bad.push(format!("seed {seed}：{a} → {z}（{}）", e.id));
            }
        }
    }
    assert!(bad.is_empty(), "{} 本\n{}", bad.len(), bad.join("\n"));
}
