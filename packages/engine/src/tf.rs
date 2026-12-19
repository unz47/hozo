//! 中間データを Terraform（HCL）にする。
//!
//! ほとんどのリソースは awscc プロバイダで書く。awscc は CloudFormation のスキーマから作られていて、
//! プロパティが 1 対 1 で対応する（名前は `snake_case`。`shape::snake`）。
//! awscc にない種類は、標準の aws プロバイダへの対応を手で書く（`tf_aws.rs`）。
//!
//! CloudFormation にしかないもの（疑似パラメータ、スタック名、パラメータ）は、Terraform の変数とデータソースにする。

use std::collections::{BTreeSet, HashMap};

use crate::cfn::Emitted;
use crate::ir::{Group, Resource, Val};
use crate::model::{Block, Mark, Section};
use crate::shape::{self, Shape, snake};
use crate::tf_aws;

/// 値の書き方。
#[derive(Clone, Copy)]
pub enum Mode<'s> {
    /// awscc の属性。キーは `snake_case` にし、型は形に合わせる。
    Shape(&'s Shape),
    /// JSON の文字列（`jsonencode(...)`）。キーは変えない。
    Json,
    /// キーをそのまま書く（手で対応を書いたもの）。
    Raw,
}

/// リソースの本体の 1 行（か、ひとかたまり）。
pub enum Item<'s> {
    /// `key = value`
    Attr(String, Val, Mode<'s>),
    /// `key { ... }`。持ち主があれば、その行に印を付ける。
    Block(String, Vec<Item<'s>>, Option<String>),
}

/// Terraform のリソース 1 つ。
pub struct TfRes<'a> {
    pub src: &'a Resource,
    pub typ: String,
    pub name: String,
    pub body: Vec<Item<'static>>,
    /// 画面の印に使う ID（もとのリソースから 2 つ以上に分けたときは、後ろに番号が付く）。
    pub block_id: String,
}

/// CloudFormation の種類 → awscc のリソースの種類（`AWS::Lambda::Function` → `awscc_lambda_function`）。
pub fn awscc_type(typ: &str) -> String {
    let mut parts = typ.split("::").skip(1);
    let service = parts.next().unwrap_or("").to_ascii_lowercase();
    let name = parts.next().unwrap_or("");
    format!("awscc_{service}_{}", snake(name))
}

/// 論理 ID から、Terraform の名前を作る（`Function1Role` → `function1_role`）。
pub fn name_of(id: &str) -> String {
    let s = snake(id);
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    for (i, ch) in c.iter().enumerate() {
        // 数字の前には `_` を入れない
        if *ch == '_' && c.get(i + 1).is_some_and(|n| n.is_ascii_digit()) {
            continue;
        }
        out.push(*ch);
    }
    out
}

/// `!Ref` が返すものの、awscc の属性名。
fn ref_attr(typ: &str) -> &'static str {
    match typ {
        "AWS::ApiGatewayV2::Api" => "api_id",
        "AWS::ApiGatewayV2::ApiMapping" => "api_mapping_id",
        "AWS::ApiGatewayV2::Authorizer" => "authorizer_id",
        "AWS::ApiGatewayV2::DomainName" => "domain_name",
        "AWS::ApiGatewayV2::Integration" => "integration_id",
        "AWS::ApiGatewayV2::Route" => "route_id",
        "AWS::ApiGatewayV2::Stage" => "stage_name",
        "AWS::AppRunner::Service" => "service_arn",
        "AWS::AppSync::DataSource" => "data_source_arn",
        "AWS::AppSync::DomainName" => "domain_name",
        "AWS::CertificateManager::Certificate" => "certificate_arn",
        "AWS::CloudFront::OriginAccessControl" => "origin_access_control_id",
        "AWS::Cognito::UserPoolClient" => "client_id",
        "AWS::DynamoDB::Table" => "table_name",
        "AWS::EC2::EIP" => "public_ip",
        "AWS::EC2::Instance" => "instance_id",
        "AWS::EC2::InternetGateway" => "internet_gateway_id",
        "AWS::EC2::NatGateway" => "nat_gateway_id",
        "AWS::EC2::RouteTable" => "route_table_id",
        "AWS::EC2::SecurityGroup" => "group_id",
        "AWS::EC2::Subnet" => "subnet_id",
        "AWS::EC2::VPC" => "vpc_id",
        "AWS::ECS::Cluster" => "cluster_name",
        "AWS::ECS::Service" => "service_arn",
        "AWS::ECS::TaskDefinition" => "task_definition_arn",
        "AWS::EFS::AccessPoint" => "access_point_id",
        "AWS::EFS::FileSystem" => "file_system_id",
        "AWS::ElastiCache::CacheCluster" => "cluster_name",
        "AWS::ElastiCache::ReplicationGroup" => "replication_group_id",
        "AWS::ElastiCache::SubnetGroup" => "cache_subnet_group_name",
        "AWS::ElasticLoadBalancingV2::Listener" => "listener_arn",
        "AWS::ElasticLoadBalancingV2::ListenerRule" => "rule_arn",
        "AWS::ElasticLoadBalancingV2::LoadBalancer" => "load_balancer_arn",
        "AWS::ElasticLoadBalancingV2::TargetGroup" => "target_group_arn",
        "AWS::Events::EventBus" => "name",
        "AWS::IAM::InstanceProfile" => "instance_profile_name",
        "AWS::IAM::Role" => "role_name",
        "AWS::Kinesis::Stream" => "name",
        "AWS::KinesisFirehose::DeliveryStream" => "delivery_stream_name",
        "AWS::Lambda::Function" => "function_name",
        "AWS::Logs::LogGroup" => "log_group_name",
        "AWS::OpenSearchService::Domain" => "domain_name",
        "AWS::RDS::DBCluster" => "db_cluster_identifier",
        "AWS::RDS::DBInstance" => "db_instance_identifier",
        "AWS::RDS::DBSubnetGroup" => "db_subnet_group_name",
        "AWS::Route53::HostedZone" => "hosted_zone_id",
        "AWS::S3::Bucket" => "bucket_name",
        "AWS::SecretsManager::Secret" => "secret_id",
        "AWS::SES::EmailIdentity" => "email_identity",
        "AWS::SES::ReceiptRuleSet" => "rule_set_name",
        "AWS::SNS::Topic" => "topic_arn",
        "AWS::SQS::Queue" => "queue_url",
        "AWS::StepFunctions::StateMachine" => "arn",
        _ => "id",
    }
}

/// awscc で、JSON の文字列として書く項目（CloudFormation のスキーマではオブジェクト）。
fn json_string(typ: &str, key: &str) -> bool {
    matches!(
        (typ, key),
        ("AWS::ApiGatewayV2::Route", "RequestParameters") | ("AWS::DynamoDB::Table", "KeySchema")
    )
}

/// 名前の付いたものの、書き方。
pub struct Names {
    /// 論理 ID → (Terraform の種類, 名前, もとの種類)。参照に使う。
    pub res: HashMap<String, (String, String, &'static str)>,
    /// 論理 ID → 分けたときの全部（`depends_on` に使う）。
    pub all: HashMap<String, Vec<String>>,
    /// パラメータの論理 ID → (変数名, SSM のパラメータか)。
    pub params: HashMap<String, (String, bool)>,
}

/// 使った変数とデータソース。
#[derive(Default)]
struct Needs {
    stack_name: bool,
    account: bool,
    partition: bool,
    zones: bool,
    aws: bool,
}

struct Writer<'n> {
    out: Emitted,
    names: &'n Names,
    needs: Needs,
}

fn ident(k: &str) -> bool {
    let mut c = k.chars();
    c.next()
        .is_some_and(|f| f.is_ascii_alphabetic() || f == '_')
        && c.all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
}

/// HCL の文字列の中身（`${` と `%{` は、そのままの文字にする）。
fn escape(t: &str) -> String {
    t.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
        .replace("${", "$${")
        .replace("%{", "%%{")
}

fn quote(t: &str) -> String {
    format!("\"{}\"", escape(t))
}

fn pad(n: usize) -> String {
    " ".repeat(n)
}

fn unwrap(v: &Val) -> (Option<&str>, &Val) {
    match v {
        Val::Owned(owner, inner) => (Some(owner.as_str()), unwrap(inner).1),
        other => (None, other),
    }
}

impl Writer<'_> {
    fn push(&mut self, line: String) {
        self.out.lines.push(line);
    }

    fn mark(&mut self, owner: Option<&str>, start: usize) {
        if let Some(owner) = owner {
            self.out.marks.push(Mark {
                owner: owner.to_string(),
                start,
                end: self.out.lines.len(),
            });
        }
    }

    /// 参照を、Terraform の式にする。
    fn reference(&mut self, v: &Val) -> String {
        match v {
            Val::Ref(id) => match id.as_str() {
                "AWS::Region" => "var.region".into(),
                "AWS::StackName" => {
                    self.needs.stack_name = true;
                    "var.stack_name".into()
                }
                "AWS::AccountId" => {
                    self.needs.account = true;
                    "data.aws_caller_identity.current.account_id".into()
                }
                "AWS::Partition" => {
                    self.needs.partition = true;
                    "data.aws_partition.current.partition".into()
                }
                "AWS::URLSuffix" => {
                    self.needs.partition = true;
                    "data.aws_partition.current.dns_suffix".into()
                }
                _ => {
                    if let Some((var, ssm)) = self.names.params.get(id) {
                        return if *ssm {
                            self.needs.aws = true;
                            format!("data.aws_ssm_parameter.{var}.insecure_value")
                        } else {
                            format!("var.{var}")
                        };
                    }
                    match self.names.res.get(id) {
                        Some((typ, name, cfn)) => {
                            let attr = if typ.starts_with("aws_") {
                                tf_aws::ref_attr(cfn)
                            } else {
                                ref_attr(cfn)
                            };
                            format!("{typ}.{name}.{attr}")
                        }
                        None => format!("var.{}", name_of(id)),
                    }
                }
            },
            Val::GetAtt(id, attr) => match self.names.res.get(id) {
                Some((typ, name, cfn)) => {
                    let path = if typ.starts_with("aws_") {
                        tf_aws::att(cfn, attr)
                    } else if attr == "Id" {
                        // awscc では、`id` は Terraform の ID に使われているので、種類の名前が頭に付く
                        format!("{}_id", snake(cfn.rsplit("::").next().unwrap_or("")))
                    } else {
                        attr.split('.').map(snake).collect::<Vec<_>>().join(".")
                    };
                    format!("{typ}.{name}.{path}")
                }
                None => format!("var.{}", name_of(id)),
            },
            _ => String::new(),
        }
    }

    /// `${論理ID.属性}` を含む文字列を、式の埋めこみのある文字列にする。
    fn sub(&mut self, text: &str) -> String {
        let mut out = String::from("\"");
        let mut rest = text;
        while let Some(start) = rest.find("${") {
            out.push_str(&escape(&rest[..start]));
            let after = &rest[start + 2..];
            let Some(end) = after.find('}') else {
                out.push_str(&escape(&rest[start..]));
                rest = "";
                break;
            };
            let name = &after[..end];
            if let Some(lit) = name.strip_prefix('!') {
                out.push_str(&escape(&format!("${{{lit}}}")));
            } else {
                let v = match name.split_once('.') {
                    Some((id, attr)) => Val::GetAtt(id.to_string(), attr.to_string()),
                    None => Val::Ref(name.to_string()),
                };
                let expr = self.reference(&v);
                out.push_str(&format!("${{{expr}}}"));
            }
            rest = &after[end + 1..];
        }
        out.push_str(&escape(rest));
        out.push('"');
        out
    }

    fn scalar(&mut self, v: &Val, want: &Shape) -> String {
        match (v, want) {
            (Val::Str(t), Shape::Num) if t.trim().parse::<f64>().is_ok() => t.trim().to_string(),
            (Val::Str(t), Shape::Bool) if t == "true" || t == "false" => t.clone(),
            (Val::Num(n), Shape::Str) => quote(&n.to_string()),
            (Val::Bool(b), Shape::Str) => quote(&b.to_string()),
            (Val::Str(t) | Val::Text(t), _) => quote(t),
            (Val::Num(n), _) => n.to_string(),
            (Val::Bool(b), _) => b.to_string(),
            (Val::Ref(_) | Val::GetAtt(..), _) => self.reference(v),
            (Val::Sub(t), _) => self.sub(t),
            (Val::Zone(i), _) => {
                self.needs.zones = true;
                self.needs.aws = true;
                format!("data.aws_availability_zones.available.names[{i}]")
            }
            (Val::List(_), _) => "[]".into(),
            (Val::Map(_), _) => "{}".into(),
            (Val::Owned(_, inner), _) => self.scalar(inner, want),
        }
    }

    /// 値を書く。`head` は値の前の文字（`key =` か字下げだけ）、`tail` は後ろの文字。
    fn value(
        &mut self,
        head: String,
        v: &Val,
        shape: &Shape,
        mode: Mode,
        indent: usize,
        tail: &str,
    ) {
        // awscc で JSON の文字列になる項目は、`jsonencode(...)` で包む
        if matches!(mode, Mode::Shape(_))
            && *shape == Shape::Json
            && matches!(v, Val::Map(_) | Val::List(_))
        {
            let sep = if head.trim().is_empty() { "" } else { " " };
            let close = format!("){tail}");
            return self.value(
                format!("{head}{sep}jsonencode("),
                v,
                shape,
                Mode::Json,
                indent,
                &close,
            );
        }
        let sep = if head.trim().is_empty() || head.ends_with('(') {
            ""
        } else {
            " "
        };
        match v {
            // CloudFormation の関数のまま書いてあるもの
            Val::Map(entries) if entries.len() == 1 && entries[0].0 == "Fn::Base64" => {
                let inner = self.scalar(unwrap(&entries[0].1).1, &Shape::Str);
                self.push(format!("{head}{sep}base64encode({inner}){tail}"));
            }
            Val::Map(entries) if !entries.is_empty() => {
                self.push(format!("{head}{sep}{{"));
                let mut runs = Vec::new();
                for (k, child) in entries {
                    let (key, child_shape, child_mode) = match mode {
                        Mode::Shape(_) if shape.keeps_keys() => (k.clone(), shape.value(), mode),
                        Mode::Shape(_) => (snake(k), shape.field(k), Mode::Shape(shape.field(k))),
                        Mode::Json | Mode::Raw => (k.clone(), shape, mode),
                    };
                    let key = if ident(&key) { key } else { quote(&key) };
                    let (owner, inner) = unwrap(child);
                    let at = self.out.lines.len();
                    self.value(
                        format!("{}{key} =", pad(indent + 2)),
                        inner,
                        child_shape,
                        child_mode,
                        indent + 2,
                        "",
                    );
                    self.mark(owner, at);
                    runs.push((at, self.out.lines.len() - at, key.len()));
                }
                align(&mut self.out.lines, &runs, indent + 2);
                self.push(format!("{}}}{tail}", pad(indent)));
            }
            Val::List(items) if !items.is_empty() => {
                let simple = items
                    .iter()
                    .all(|i| !matches!(unwrap(i).1, Val::Map(_) | Val::List(_) | Val::Text(_)));
                let owned = items.iter().any(|i| matches!(i, Val::Owned(..)));
                if simple && !owned {
                    let inline: Vec<String> = items
                        .iter()
                        .map(|i| self.scalar(unwrap(i).1, shape))
                        .collect();
                    let one = format!("{head}{sep}[{}]{tail}", inline.join(", "));
                    if one.len() <= 100 {
                        self.push(one);
                        return;
                    }
                }
                self.push(format!("{head}{sep}["));
                for item in items {
                    let (owner, inner) = unwrap(item);
                    let at = self.out.lines.len();
                    self.value(pad(indent + 2), inner, shape, mode, indent + 2, ",");
                    self.mark(owner, at);
                }
                self.push(format!("{}]{tail}", pad(indent)));
            }
            Val::Text(text) => {
                // 字下げを外すヒアドキュメント
                self.push(format!("{head}{sep}<<-EOT"));
                for line in text.lines() {
                    let body = line.replace("${", "$${").replace("%{", "%%{");
                    self.push(format!("{}{body}", pad(indent + 2)).trim_end().to_string());
                }
                self.push(format!("{}EOT{tail}", pad(indent)));
            }
            other => {
                let lead = if head.trim().is_empty() {
                    head
                } else {
                    format!("{head} ")
                };
                let text = self.scalar(other, shape);
                self.push(format!("{lead}{text}{tail}"));
            }
        }
    }

    /// 属性 1 つ。JSON の文字列にするものは `jsonencode(...)` で包む。
    fn attr(&mut self, key: &str, v: &Val, mode: Mode, indent: usize) {
        let (owner, inner) = unwrap(v);
        let at = self.out.lines.len();
        let head = format!("{}{key} =", pad(indent));
        match mode {
            Mode::Json if matches!(inner, Val::Map(_) | Val::List(_)) => {
                self.value(
                    format!("{head} jsonencode("),
                    inner,
                    &Shape::Json,
                    Mode::Json,
                    indent,
                    ")",
                );
            }
            Mode::Json => self.value(head, inner, &Shape::Json, Mode::Json, indent, ""),
            Mode::Shape(s) => self.value(head, inner, s, mode, indent, ""),
            Mode::Raw => self.value(head, inner, &Shape::Any, Mode::Raw, indent, ""),
        }
        self.mark(owner, at);
    }

    fn body(&mut self, items: &[Item], indent: usize) {
        let mut runs = Vec::new();
        for item in items {
            match item {
                Item::Attr(k, v, mode) => {
                    let at = self.out.lines.len();
                    self.attr(k, v, *mode, indent);
                    runs.push((at, self.out.lines.len() - at, k.len()));
                }
                Item::Block(k, inner, owner) => {
                    let at = self.out.lines.len();
                    if inner.is_empty() {
                        self.push(format!("{}{k} {{}}", pad(indent)));
                    } else {
                        self.push(format!("{}{k} {{", pad(indent)));
                        self.body(inner, indent + 2);
                        self.push(format!("{}}}", pad(indent)));
                    }
                    self.mark(owner.as_deref(), at);
                    // ブロックで、そろえる並びが切れる
                    runs.push((at, 2, 0));
                }
            }
        }
        align(&mut self.out.lines, &runs, indent);
    }
}

/// 続けて並ぶ 1 行の属性の `=` をそろえる（`terraform fmt` と同じ）。`runs` は (行, 行数, キーの長さ)。
fn align(lines: &mut [String], runs: &[(usize, usize, usize)], indent: usize) {
    let mut group: Vec<(usize, usize)> = Vec::new();
    let flush = |lines: &mut [String], group: &mut Vec<(usize, usize)>| {
        let width = group.iter().map(|(_, k)| *k).max().unwrap_or(0);
        for &(at, k) in group.iter() {
            let line = &mut lines[at];
            let split = indent + k;
            if line.len() > split && line[split..].starts_with(" =") {
                line.insert_str(split, &" ".repeat(width - k));
            }
        }
        group.clear();
    };
    for &(at, count, key) in runs {
        if count == 1 && key > 0 {
            group.push((at, key));
        } else {
            flush(lines, &mut group);
        }
    }
    flush(lines, &mut group);
}

/// CloudFormation のパラメータの型 → Terraform の型。
fn var_type(t: &str) -> &'static str {
    match t {
        "Number" => "number",
        "CommaDelimitedList" => "list(string)",
        t if t.starts_with("List<") => "list(string)",
        _ => "string",
    }
}

fn param_field<'v>(def: &'v Val, key: &str) -> Option<&'v Val> {
    match def {
        Val::Map(e) => e.iter().find(|(k, _)| k == key).map(|(_, v)| v),
        _ => None,
    }
}

const SECTIONS: [(Group, &str, &str); 3] = [
    (Group::Part, "部品", "Parts"),
    (Group::Permission, "権限", "Permissions"),
    (Group::Wiring, "配線", "Wiring"),
];

pub fn emit(params: &[(String, Val)], resources: &[Resource], en: bool, region: &str) -> Emitted {
    if resources.is_empty() {
        return Emitted::default();
    }
    // リソースを Terraform の形にする
    let mut tfs: Vec<TfRes> = Vec::new();
    for r in resources {
        match tf_aws::convert(r, resources) {
            Some(list) => tfs.extend(list),
            None => {
                let shape = shape::of(r.typ);
                let body = match &r.props {
                    Val::Map(entries) => entries
                        .iter()
                        .map(|(k, v)| {
                            let mode = if json_string(r.typ, k) || *shape.field(k) == Shape::Json {
                                Mode::Json
                            } else {
                                Mode::Shape(shape.field(k))
                            };
                            Item::Attr(snake(k), v.clone(), mode)
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                tfs.push(TfRes {
                    src: r,
                    typ: awscc_type(r.typ),
                    name: name_of(&r.id),
                    body,
                    block_id: r.id.clone(),
                });
            }
        }
    }

    // 名前の表
    let mut names = Names {
        res: HashMap::new(),
        all: HashMap::new(),
        params: HashMap::new(),
    };
    let mut used = BTreeSet::new();
    for t in &mut tfs {
        while !used.insert((t.typ.clone(), t.name.clone())) {
            t.name.push('_');
        }
        names
            .res
            .entry(t.src.id.clone())
            .or_insert((t.typ.clone(), t.name.clone(), t.src.typ));
        names
            .all
            .entry(t.src.id.clone())
            .or_default()
            .push(format!("{}.{}", t.typ, t.name));
    }
    // AppSync のスキーマは API に書くので、スキーマを待つものは API を待つ
    for r in resources
        .iter()
        .filter(|r| r.typ == "AWS::AppSync::GraphQLSchema")
    {
        if let Val::Map(e) = &r.props
            && let Some((_, Val::GetAtt(api, _))) = e.iter().find(|(k, _)| k == "ApiId")
            && let Some(addr) = names.all.get(api).cloned()
        {
            names.all.insert(r.id.clone(), addr);
        }
    }
    let mut ssm_params = Vec::new();
    for (name, def) in params {
        let t = match param_field(def, "Type") {
            Some(Val::Str(t)) => t.as_str(),
            _ => "String",
        };
        let ssm = t.starts_with("AWS::SSM::Parameter::Value<");
        names.params.insert(name.clone(), (name_of(name), ssm));
        if ssm {
            ssm_params.push(name);
        }
    }

    let mut w = Writer {
        out: Emitted::default(),
        names: &names,
        needs: Needs::default(),
    };
    if tfs.iter().any(|t| t.typ.starts_with("aws_")) || !ssm_params.is_empty() {
        w.needs.aws = true;
    }

    // 本体（あとで頭に設定を足すので、行番号はあとでずらす）
    for (group, ja, english) in SECTIONS {
        let mut items: Vec<&TfRes> = tfs.iter().filter(|t| t.src.group == group).collect();
        if items.is_empty() {
            continue;
        }
        items.sort_by_key(|t| t.src.order);
        let section_start = w.out.lines.len();
        w.push(format!("# ── {} ──", if en { english } else { ja }));
        for t in &items {
            w.push(String::new());
            let start = w.out.lines.len();
            if !t.src.comment.is_empty() {
                w.push(format!("# {}", t.src.comment));
            }
            w.push(format!("resource \"{}\" \"{}\" {{", t.typ, t.name));
            w.body(&t.body, 2);
            let deps: Vec<String> = t
                .src
                .depends_on
                .iter()
                .flat_map(|d| names.all.get(d).cloned().unwrap_or_default())
                .collect();
            if !deps.is_empty() {
                w.push(String::new());
                w.push(format!("  depends_on = [{}]", deps.join(", ")));
            }
            if t.src.deletion_policy.is_some_and(|p| p != "Delete") {
                w.push(String::new());
                w.push(format!(
                    "  # {}",
                    if en {
                        "Keeps the data: Terraform refuses plans that destroy it. Deleting this block still destroys it (use a removed block to keep it)"
                    } else {
                        "データを守る：消す計画は Terraform が止める。ただし、このブロックごと消すと実物も消える（残すなら removed ブロック）"
                    }
                ));
                w.push("  lifecycle {".into());
                w.push("    prevent_destroy = true".into());
                w.push("  }".into());
            }
            w.push("}".into());
            w.out.blocks.push(Block {
                id: t.block_id.clone(),
                typ: t.src.typ.to_string(),
                group,
                owners: t.src.owners.clone(),
                title: t.src.comment.clone(),
                start,
                end: w.out.lines.len(),
            });
        }
        w.out.sections.push(Section {
            group,
            start: section_start,
            end: w.out.lines.len(),
            count: items.len(),
        });
        w.push(String::new());
    }
    while w.out.lines.last().is_some_and(|l| l.is_empty()) {
        w.out.lines.pop();
    }

    // パラメータ（値の中で疑似パラメータを使うと、要るものが増えるので先に書く）
    let vars: Vec<String>;
    {
        let mut pw = Writer {
            out: Emitted::default(),
            names: &names,
            needs: Needs::default(),
        };
        for (name, def) in params {
            let (var, ssm) = &names.params[name];
            pw.push(String::new());
            if *ssm {
                pw.push(format!("data \"aws_ssm_parameter\" \"{var}\" {{"));
                let path = param_field(def, "Default")
                    .cloned()
                    .unwrap_or(Val::Str(String::new()));
                pw.attr("name", &path, Mode::Raw, 2);
                pw.push("}".into());
                continue;
            }
            pw.push(format!("variable \"{var}\" {{"));
            let t = match param_field(def, "Type") {
                Some(Val::Str(t)) => var_type(t),
                _ => "string",
            };
            let mut items = vec![Item::Attr(
                "type".into(),
                Val::Str(String::new()),
                Mode::Raw,
            )];
            if let Some(d) = param_field(def, "Description") {
                items.push(Item::Attr("description".into(), d.clone(), Mode::Raw));
            }
            if let Some(d) = param_field(def, "Default") {
                items.push(Item::Attr("default".into(), d.clone(), Mode::Raw));
            }
            let at = pw.out.lines.len();
            pw.body(&items, 2);
            // 型はそのまま書く（文字列にしない）
            pw.out.lines[at] = pw.out.lines[at].replace("\"\"", t);
            pw.push("}".into());
        }
        vars = pw.out.lines;
        w.needs.stack_name |= pw.needs.stack_name;
    }

    // 頭：プロバイダ、変数、データソース
    let n = &w.needs;
    let mut head: Vec<String> = vec![
        "terraform {".into(),
        "  required_providers {".into(),
        "    awscc = {".into(),
        "      source  = \"hashicorp/awscc\"".into(),
        "      version = \"~> 1.0\"".into(),
        "    }".into(),
    ];
    let aws = n.aws || n.account || n.partition || n.zones;
    if aws {
        head.extend([
            "    aws = {".into(),
            "      source  = \"hashicorp/aws\"".into(),
            "      version = \"~> 6.0\"".into(),
            "    }".into(),
        ]);
    }
    head.extend(["  }".into(), "}".into(), String::new()]);
    head.extend([
        "provider \"awscc\" {".into(),
        "  region = var.region".into(),
        "}".into(),
    ]);
    if aws {
        head.extend([
            String::new(),
            "provider \"aws\" {".into(),
            "  region = var.region".into(),
            "}".into(),
        ]);
    }
    let region = if region.is_empty() {
        "ap-northeast-1"
    } else {
        region
    };
    head.extend([
        String::new(),
        "variable \"region\" {".into(),
        "  type    = string".into(),
        format!("  default = {}", quote(region)),
        "}".into(),
    ]);
    if n.stack_name {
        head.extend([
            String::new(),
            format!(
                "# {}",
                if en {
                    "Used at the start of names, like the stack name in CloudFormation"
                } else {
                    "名前の頭に付ける（CloudFormation のスタック名の代わり）"
                }
            ),
            "variable \"stack_name\" {".into(),
            "  type    = string".into(),
            "  default = \"app\"".into(),
            "}".into(),
        ]);
    }
    head.extend(vars);
    if n.account {
        head.extend([
            String::new(),
            "data \"aws_caller_identity\" \"current\" {}".into(),
        ]);
    }
    if n.partition {
        head.extend([
            String::new(),
            "data \"aws_partition\" \"current\" {}".into(),
        ]);
    }
    if n.zones {
        head.extend([
            String::new(),
            "data \"aws_availability_zones\" \"available\" {".into(),
            "  state = \"available\"".into(),
            "}".into(),
        ]);
    }
    head.push(String::new());

    let shift = head.len();
    let mut out = w.out;
    for b in &mut out.blocks {
        b.start += shift;
        b.end += shift;
    }
    for m in &mut out.marks {
        m.start += shift;
        m.end += shift;
    }
    for s in &mut out.sections {
        s.start += shift;
        s.end += shift;
    }
    head.extend(out.lines);
    out.lines = head;
    out
}
