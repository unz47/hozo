//! 値の形（`data/shapes.json`）と、名前の書きかえ。CDK と Terraform に書き出すときに使う。
//!
//! 表は CloudFormation のリソーススキーマから作る（`apps/web/scripts/shapes.mjs`）。
//! キーは CloudFormation のプロパティ名で、配列は要素の形で書いてある。
//! 表にない項目は「決まった項目を持つオブジェクト」として扱う（キーの名前は書き出す形式に合わせて変える）。

use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Debug, PartialEq)]
pub enum Shape {
    Str,
    Num,
    Bool,
    /// 形の決まっていない JSON（IAM のポリシーなど）。キーの名前は変えない。
    Json,
    /// 名前を自由に付けるマップ。キーの名前は変えず、値は中の形で書く。
    Map(Box<Shape>),
    /// 決まった項目を持つオブジェクト。
    Obj(HashMap<String, Shape>),
    /// 分からない（オブジェクトとして扱う）。
    Any,
}

static ANY: Shape = Shape::Any;

impl Shape {
    fn parse(v: &serde_json::Value) -> Shape {
        use serde_json::Value as J;
        match v {
            J::String(t) => match t.as_str() {
                "s" => Shape::Str,
                "n" => Shape::Num,
                "b" => Shape::Bool,
                "j" => Shape::Json,
                "m" => Shape::Map(Box::new(Shape::Any)),
                _ => Shape::Any,
            },
            J::Object(m) => match m.get("*") {
                Some(inner) => Shape::Map(Box::new(Shape::parse(inner))),
                None => Shape::Obj(
                    m.iter()
                        .map(|(k, v)| (k.clone(), Shape::parse(v)))
                        .collect(),
                ),
            },
            _ => Shape::Any,
        }
    }

    /// オブジェクトの項目 `key` の形。
    pub fn field(&self, key: &str) -> &Shape {
        match self {
            Shape::Obj(m) => m.get(key).unwrap_or(&ANY),
            Shape::Json => self,
            _ => &ANY,
        }
    }

    /// マップの値の形。
    pub fn value(&self) -> &Shape {
        match self {
            Shape::Map(inner) => inner,
            Shape::Json => self,
            _ => &ANY,
        }
    }

    /// キーの名前を変えない形か（JSON とマップ）。
    pub fn keeps_keys(&self) -> bool {
        matches!(self, Shape::Json | Shape::Map(_))
    }
}

fn table() -> &'static HashMap<String, Shape> {
    static TABLE: OnceLock<HashMap<String, Shape>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let doc: serde_json::Value =
            serde_json::from_str(include_str!("../data/shapes.json")).unwrap_or_default();
        let Some(types) = doc.as_object() else {
            return HashMap::new();
        };
        types
            .iter()
            .map(|(k, v)| (k.clone(), Shape::parse(v)))
            .collect()
    })
}

/// リソースの種類（`AWS::Lambda::Function` など）のプロパティの形。
pub fn of(typ: &str) -> &'static Shape {
    table().get(typ).unwrap_or(&ANY)
}

/// 表に載っている種類か。
pub fn known(typ: &str) -> bool {
    table().contains_key(typ)
}

/// 語に分ける。大文字の連なりは、最後の 1 文字が次の語の頭になる（`DBInstance` → `DB`・`Instance`）。
/// 数字のあとの小文字は、次の語の頭にする（`M2ts` → `M2`・`ts`）。CDK の名前の付け方に合わせてある。
fn words(name: &str) -> Vec<String> {
    // CDK が 1 語として扱う複数形
    let name = name.replace("ARNs", "Arns").replace("VPCs", "Vpcs");
    let c: Vec<char> = name.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    for i in 0..c.len() {
        let (ch, prev, next) = (c[i], i.checked_sub(1).map(|j| c[j]), c.get(i + 1));
        let split = match prev {
            None => false,
            Some(p) if ch.is_ascii_uppercase() => {
                p.is_ascii_lowercase()
                    || p.is_ascii_digit()
                    || (p.is_ascii_uppercase() && next.is_some_and(|n| n.is_ascii_lowercase()))
            }
            Some(p) => ch.is_ascii_lowercase() && p.is_ascii_digit(),
        };
        if split && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        cur.push(ch);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// CDK のプロパティ名（`DBInstanceClass` → `dbInstanceClass`、`VPCs` → `vpcs`）。
pub fn camel(name: &str) -> String {
    let mut out = String::new();
    for (i, w) in words(name).iter().enumerate() {
        let lower = w.to_ascii_lowercase();
        if i == 0 {
            out.push_str(&lower);
        } else {
            let mut chars = lower.chars();
            if let Some(first) = chars.next() {
                out.push(first.to_ascii_uppercase());
                out.extend(chars);
            }
        }
    }
    out
}

/// CDK の属性名などに使う、頭が大文字の形（`Endpoint.Address` は点を外して `EndpointAddress`）。
pub fn pascal(name: &str) -> String {
    let joined: String = name.chars().filter(|c| *c != '.').collect();
    let mut c = camel(&joined);
    if let Some(first) = c.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    c
}

/// Terraform（awscc）の属性名（`DBInstanceClass` → `db_instance_class`、`VPCs` → `vp_cs`）。
/// awscc プロバイダの名前の付け方に合わせてある（`CloudWatch` などは 1 語とみなす）。
pub fn snake(name: &str) -> String {
    let name = name
        .replace("CloudWatch", "Cloudwatch")
        .replace("CloudFormation", "Cloudformation")
        .replace("CloudFront", "Cloudfront")
        .replace("FSx", "Fsx");
    let c: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for i in 0..c.len() {
        let (ch, prev, next) = (c[i], i.checked_sub(1).map(|j| c[j]), c.get(i + 1));
        if ch.is_ascii_uppercase() {
            if let Some(p) = prev
                && (!p.is_ascii_uppercase() || next.is_some_and(|n| n.is_ascii_lowercase()))
                && !out.ends_with('_')
            {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else if ch.is_ascii_digit() {
            if prev.is_some_and(|p| p.is_ascii_lowercase()) {
                out.push('_');
            }
            out.push(ch);
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cdk_の名前() {
        for (from, to) in [
            ("MemorySize", "memorySize"),
            ("DBInstanceClass", "dbInstanceClass"),
            ("SSESpecification", "sseSpecification"),
            ("KMSMasterKeyID", "kmsMasterKeyId"),
            ("VPCs", "vpcs"),
            ("TargetGroupARNs", "targetGroupArns"),
            ("S3Bucket", "s3Bucket"),
            ("M2tsSettings", "m2TsSettings"),
            ("GraphQLUrl", "graphQlUrl"),
            ("Ipv6CidrBlock", "ipv6CidrBlock"),
            ("PreferredCacheClusterAZs", "preferredCacheClusterAZs"),
        ] {
            assert_eq!(camel(from), to, "{from}");
        }
        assert_eq!(pascal("Endpoint.Address"), "EndpointAddress");
        assert_eq!(pascal("DNSName"), "DnsName");
    }

    #[test]
    fn terraform_の名前() {
        for (from, to) in [
            ("MemorySize", "memory_size"),
            ("DBInstanceClass", "db_instance_class"),
            ("VPCs", "vp_cs"),
            ("MaxRecordSizeInKiB", "max_record_size_in_ki_b"),
            ("DkimDNSTokenName1", "dkim_dns_token_name_1"),
            ("GraphQLApi", "graph_ql_api"),
            ("S3Bucket", "s3_bucket"),
            ("DomainEndpointV2", "domain_endpoint_v2"),
            ("Ipv6CidrBlock", "ipv_6_cidr_block"),
            ("CloudWatchLogsRoleArn", "cloudwatch_logs_role_arn"),
            ("CanonicalHostedZoneID", "canonical_hosted_zone_id"),
        ] {
            assert_eq!(snake(from), to, "{from}");
        }
    }

    #[test]
    fn 形の表() {
        let f = of("AWS::Lambda::Function");
        assert_eq!(f.field("MemorySize"), &Shape::Num);
        assert!(f.field("Environment").field("Variables").keeps_keys());
        assert_eq!(
            of("AWS::IAM::Role").field("AssumeRolePolicyDocument"),
            &Shape::Json
        );
        assert_eq!(
            of("AWS::IAM::Role").field("Policies").field("PolicyName"),
            &Shape::Str
        );
    }
}
