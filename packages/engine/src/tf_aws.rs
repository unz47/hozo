//! awscc プロバイダにない種類を、手で Terraform に対応させる。
//!
//! awscc（1.x）には、CloudFront のディストリビューション、Cognito のユーザープール、WAF の Web ACL、
//! IAM ポリシー、SNS・SQS のリソース側ポリシー、SES の受信ルール、AppSync のスキーマがない。
//! これらは、標準の aws プロバイダ（6.x）で書く（IAM ポリシーだけは、awscc のロールごとのポリシーにする）。
//!
//! aws プロバイダは、入れ子を「ブロック」で書き、繰り返すものは単数形の名前のブロックを並べる。
//! 名前はおおむね CloudFormation の名前の `snake_case` なので、違うところだけを表に書く。
//! CloudFormation では省けて、aws プロバイダでは必須の欄は、CloudFormation の初期値を足す。

use crate::ir::{Resource, Val, sub};
use crate::shape::snake;
use crate::tf::{Item, Mode, TfRes, name_of};

/// `!Ref` が返すものの、aws プロバイダの属性名。
pub fn ref_attr(typ: &str) -> &'static str {
    match typ {
        "AWS::AppSync::GraphQLApi" => "arn",
        _ => "id",
    }
}

/// `!GetAtt` の属性の、aws プロバイダでの書き方。
pub fn att(typ: &str, attr: &str) -> String {
    match (typ, attr) {
        ("AWS::AppSync::GraphQLApi", "ApiId") => "id".into(),
        ("AWS::AppSync::GraphQLApi", "GraphQLUrl") => "uris[\"GRAPHQL\"]".into(),
        ("AWS::AppSync::GraphQLApi", "RealtimeUrl") => "uris[\"REALTIME\"]".into(),
        ("AWS::Cognito::UserPool", "ProviderName") => "endpoint".into(),
        ("AWS::Cognito::UserPool", "UserPoolId") => "id".into(),
        _ => attr.split('.').map(snake).collect::<Vec<_>>().join("."),
    }
}

/// 名前の書きかえの表。
struct Rules {
    /// 道すじ（`Origins.Id` など。配列の番号は入れない）→ 名前。
    rename: &'static [(&'static str, &'static str)],
    /// 中身を、1 つ上に出すもの（`Policies` の中の `PasswordPolicy` を、じかに置く、など）。
    hoist: &'static [&'static str],
    /// ブロックにせず、マップのまま属性にするもの。
    attrs: &'static [&'static str],
    /// JSON の文字列にするもの。
    json: &'static [&'static str],
    /// ここでは書かないもの（呼んだ側が書く）。
    skip: &'static [&'static str],
}

const NONE: Rules = Rules {
    rename: &[],
    hoist: &[],
    attrs: &[],
    json: &[],
    skip: &[],
};

fn unwrap(v: &Val) -> (Option<String>, &Val) {
    match v {
        Val::Owned(owner, inner) => (Some(owner.clone()), unwrap(inner).1),
        other => (None, other),
    }
}

fn get<'v>(v: &'v Val, key: &str) -> Option<&'v Val> {
    match unwrap(v).1 {
        Val::Map(e) => e.iter().find(|(k, _)| k == key).map(|(_, v)| v),
        _ => None,
    }
}

/// CloudFormation のタグの並び（`Key`・`Value`）を、マップにする。
fn tags(v: &Val) -> Option<Val> {
    let Val::List(items) = unwrap(v).1 else {
        return None;
    };
    let mut out = Vec::new();
    for item in items {
        let (Some(Val::Str(k)), Some(value)) = (get(item, "Key"), get(item, "Value")) else {
            return None;
        };
        out.push((k.clone(), value.clone()));
    }
    Some(Val::Map(out))
}

/// オブジェクトを、属性とブロックの並びにする。属性が先、ブロックがあと。
fn blocks(v: &Val, rules: &Rules, path: &str) -> Vec<Item<'static>> {
    let Val::Map(entries) = unwrap(v).1 else {
        return Vec::new();
    };
    let mut attrs = Vec::new();
    let mut nested = Vec::new();
    for (k, child) in entries {
        let p = if path.is_empty() {
            k.clone()
        } else {
            format!("{path}.{k}")
        };
        if rules.skip.contains(&p.as_str()) {
            continue;
        }
        if rules.hoist.contains(&p.as_str()) {
            let (items_a, items_b): (Vec<_>, Vec<_>) = blocks(child, rules, &p)
                .into_iter()
                .partition(|i| matches!(i, Item::Attr(..)));
            attrs.extend(items_a);
            nested.extend(items_b);
            continue;
        }
        let name = rules
            .rename
            .iter()
            .find(|(from, _)| *from == p)
            .map(|(_, to)| to.to_string())
            .unwrap_or_else(|| snake(k));
        let (owner, inner) = unwrap(child);
        if rules.json.contains(&p.as_str()) {
            attrs.push(Item::Attr(name, child.clone(), Mode::Json));
            continue;
        }
        if k == "Tags"
            && let Some(map) = tags(inner)
        {
            attrs.push(Item::Attr("tags".into(), map, Mode::Raw));
            continue;
        }
        if rules.attrs.contains(&p.as_str()) {
            attrs.push(Item::Attr(name, child.clone(), Mode::Raw));
            continue;
        }
        match inner {
            Val::Map(_) => nested.push(Item::Block(name, blocks(inner, rules, &p), owner)),
            Val::List(items)
                if !items.is_empty()
                    && items.iter().all(|i| matches!(unwrap(i).1, Val::Map(_))) =>
            {
                for item in items {
                    let (item_owner, _) = unwrap(item);
                    nested.push(Item::Block(
                        name.clone(),
                        blocks(item, rules, &p),
                        item_owner.or(owner.clone()),
                    ));
                }
            }
            _ => attrs.push(Item::Attr(name, child.clone(), Mode::Raw)),
        }
    }
    attrs.extend(nested);
    attrs
}

fn has(items: &[Item], name: &str) -> bool {
    items.iter().any(|i| match i {
        Item::Attr(k, ..) | Item::Block(k, ..) => k == name,
    })
}

/// 属性がなければ足す（属性の並びの最後、ブロックの前に）。
fn ensure(items: &mut Vec<Item<'static>>, name: &str, v: Val) {
    if has(items, name) {
        return;
    }
    let at = items
        .iter()
        .position(|i| matches!(i, Item::Block(..)))
        .unwrap_or(items.len());
    items.insert(at, Item::Attr(name.into(), v, Mode::Raw));
}

/// 名前が `name` のブロックの中身を、すべて変える。
fn each_block(items: &mut [Item<'static>], name: &str, f: &dyn Fn(&mut Vec<Item<'static>>)) {
    for item in items {
        if let Item::Block(k, inner, _) = item
            && k == name
        {
            f(inner);
        }
    }
}

fn strings(list: &[&str]) -> Val {
    Val::List(list.iter().map(|t| Val::Str(t.to_string())).collect())
}

fn one<'r>(r: &'r Resource, typ: &str, body: Vec<Item<'static>>) -> Vec<TfRes<'r>> {
    vec![TfRes {
        src: r,
        typ: typ.into(),
        name: name_of(&r.id),
        body,
        block_id: r.id.clone(),
    }]
}

/// 名前（必須）。CloudFormation で省いたときに付く名前の代わりに、スタック名と論理 ID から作る。
fn default_name(r: &Resource) -> Val {
    sub(&format!("${{AWS::StackName}}-{}", r.id))
}

/// 対象（`Topics`・`Queues`・`Roles`）ごとに、リソースを 1 つずつ出す。
fn per_target<'r>(
    r: &'r Resource,
    list: &str,
    typ: &str,
    make: &dyn Fn(Val) -> Vec<Item<'static>>,
) -> Vec<TfRes<'r>> {
    let targets = match get(&r.props, list).map(|v| unwrap(v).1) {
        Some(Val::List(items)) => items.clone(),
        _ => Vec::new(),
    };
    let many = targets.len() > 1;
    targets
        .into_iter()
        .enumerate()
        .map(|(i, t)| TfRes {
            src: r,
            typ: typ.into(),
            name: if many {
                format!("{}_{}", name_of(&r.id), i + 1)
            } else {
                name_of(&r.id)
            },
            body: make(t),
            block_id: if many {
                format!("{}#{}", r.id, i + 1)
            } else {
                r.id.clone()
            },
        })
        .collect()
}

const CLOUDFRONT: Rules = Rules {
    rename: &[
        ("Origins", "origin"),
        ("Origins.Id", "origin_id"),
        ("Origins.OriginCustomHeaders", "custom_header"),
        ("Origins.OriginCustomHeaders.HeaderName", "name"),
        ("Origins.OriginCustomHeaders.HeaderValue", "value"),
        ("CacheBehaviors", "ordered_cache_behavior"),
        (
            "DefaultCacheBehavior.FunctionAssociations",
            "function_association",
        ),
        (
            "CacheBehaviors.FunctionAssociations",
            "function_association",
        ),
        ("Logging", "logging_config"),
        ("CustomErrorResponses", "custom_error_response"),
        ("IPV6Enabled", "is_ipv6_enabled"),
        ("Restrictions.GeoRestriction.Locations", "locations"),
    ],
    hoist: &[],
    attrs: &[],
    json: &[],
    skip: &[],
};

fn cloudfront(r: &Resource) -> Vec<TfRes<'_>> {
    let config = get(&r.props, "DistributionConfig")
        .cloned()
        .unwrap_or(Val::Map(vec![]));
    let mut items = blocks(&config, &CLOUDFRONT, "");
    if let Some(t) = get(&r.props, "Tags").and_then(tags) {
        ensure(&mut items, "tags", t);
    }
    each_block(&mut items, "origin", &|origin| {
        each_block(origin, "custom_origin_config", &|c| {
            ensure(c, "http_port", Val::Num(80));
            ensure(c, "https_port", Val::Num(443));
            ensure(c, "origin_ssl_protocols", strings(&["TLSv1.2"]));
        });
    });
    for name in ["default_cache_behavior", "ordered_cache_behavior"] {
        each_block(&mut items, name, &|b| {
            ensure(b, "allowed_methods", strings(&["GET", "HEAD"]));
            ensure(b, "cached_methods", strings(&["GET", "HEAD"]));
        });
    }
    if !has(&items, "viewer_certificate") {
        items.push(Item::Block(
            "viewer_certificate".into(),
            vec![Item::Attr(
                "cloudfront_default_certificate".into(),
                Val::Bool(true),
                Mode::Raw,
            )],
            None,
        ));
    }
    if !has(&items, "restrictions") {
        items.push(Item::Block(
            "restrictions".into(),
            vec![Item::Block(
                "geo_restriction".into(),
                vec![Item::Attr(
                    "restriction_type".into(),
                    Val::Str("none".into()),
                    Mode::Raw,
                )],
                None,
            )],
            None,
        ));
    }
    one(r, "aws_cloudfront_distribution", items)
}

const WAF: Rules = Rules {
    rename: &[("Rules", "rule")],
    ..NONE
};

fn waf(r: &Resource) -> Vec<TfRes<'_>> {
    let mut items = blocks(&r.props, &WAF, "");
    ensure(&mut items, "name", default_name(r));
    one(r, "aws_wafv2_web_acl", items)
}

const COGNITO: Rules = Rules {
    rename: &[
        ("UserPoolName", "name"),
        ("Policies.PasswordPolicy", "password_policy"),
        (
            "AccountRecoverySetting.RecoveryMechanisms",
            "recovery_mechanism",
        ),
        ("UserPoolTags", "tags"),
        (
            "Schema.StringAttributeConstraints",
            "string_attribute_constraints",
        ),
    ],
    hoist: &["Policies"],
    attrs: &["UserPoolTags"],
    json: &[],
    skip: &["EnabledMfas"],
};

fn cognito(r: &Resource) -> Vec<TfRes<'_>> {
    let mut items = blocks(&r.props, &COGNITO, "");
    ensure(&mut items, "name", default_name(r));
    let mfas = match get(&r.props, "EnabledMfas").map(|v| unwrap(v).1) {
        Some(Val::List(l)) => l.clone(),
        _ => Vec::new(),
    };
    if mfas.contains(&Val::Str("SOFTWARE_TOKEN_MFA".into())) {
        items.push(Item::Block(
            "software_token_mfa_configuration".into(),
            vec![Item::Attr("enabled".into(), Val::Bool(true), Mode::Raw)],
            None,
        ));
    }
    one(r, "aws_cognito_user_pool", items)
}

const RECEIPT: Rules = Rules {
    hoist: &["Rule"],
    skip: &["Rule.Actions"],
    ..NONE
};

fn receipt_rule(r: &Resource) -> Vec<TfRes<'_>> {
    let mut items = blocks(&r.props, &RECEIPT, "");
    ensure(&mut items, "name", default_name(r));
    let actions = match get(&r.props, "Rule")
        .and_then(|rule| get(rule, "Actions"))
        .map(|v| unwrap(v).1)
    {
        Some(Val::List(l)) => l.clone(),
        _ => Vec::new(),
    };
    // アクションは種類ごとのブロックにして、順番を `position` で書く
    for (i, action) in actions.iter().enumerate() {
        let (owner, inner) = unwrap(action);
        let Val::Map(entries) = inner else { continue };
        for (kind, body) in entries {
            let mut b = blocks(body, &NONE, "");
            b.push(Item::Attr(
                "position".into(),
                Val::Num(i as i64 + 1),
                Mode::Raw,
            ));
            items.push(Item::Block(snake(kind), b, owner.clone()));
        }
    }
    one(r, "aws_ses_receipt_rule", items)
}

const APPSYNC: Rules = Rules {
    rename: &[
        (
            "AdditionalAuthenticationProviders",
            "additional_authentication_provider",
        ),
        ("OpenIDConnectConfig", "openid_connect_config"),
        (
            "AdditionalAuthenticationProviders.OpenIDConnectConfig",
            "openid_connect_config",
        ),
    ],
    ..NONE
};

fn appsync<'r>(r: &'r Resource, all: &[Resource]) -> Vec<TfRes<'r>> {
    let mut items = blocks(&r.props, &APPSYNC, "");
    // スキーマは、別のリソースではなく API に書く
    let schema = all.iter().find(|s| {
        s.typ == "AWS::AppSync::GraphQLSchema"
            && matches!(get(&s.props, "ApiId").map(|v| unwrap(v).1), Some(Val::GetAtt(id, _)) if *id == r.id)
    });
    if let Some(def) = schema.and_then(|s| get(&s.props, "Definition")) {
        ensure(&mut items, "schema", def.clone());
    }
    one(r, "aws_appsync_graphql_api", items)
}

/// 手で対応を書いた種類なら、Terraform のリソースにする。そうでなければ `None`（awscc で書く）。
pub fn convert<'r>(r: &'r Resource, all: &[Resource]) -> Option<Vec<TfRes<'r>>> {
    Some(match r.typ {
        "AWS::CloudFront::Distribution" => cloudfront(r),
        "AWS::WAFv2::WebACL" => waf(r),
        "AWS::Cognito::UserPool" => cognito(r),
        "AWS::SES::ReceiptRule" => receipt_rule(r),
        "AWS::AppSync::GraphQLApi" => appsync(r, all),
        // API のほうに書く
        "AWS::AppSync::GraphQLSchema" => Vec::new(),
        "AWS::IAM::Policy" => {
            let name = get(&r.props, "PolicyName")
                .cloned()
                .unwrap_or(Val::Str(r.id.clone()));
            let doc = get(&r.props, "PolicyDocument")
                .cloned()
                .unwrap_or(Val::Map(vec![]));
            per_target(r, "Roles", "awscc_iam_role_policy", &|role| {
                vec![
                    Item::Attr("role_name".into(), role, Mode::Raw),
                    Item::Attr("policy_name".into(), name.clone(), Mode::Raw),
                    Item::Attr("policy_document".into(), doc.clone(), Mode::Json),
                ]
            })
        }
        "AWS::SNS::TopicPolicy" => {
            let doc = get(&r.props, "PolicyDocument")
                .cloned()
                .unwrap_or(Val::Map(vec![]));
            per_target(r, "Topics", "aws_sns_topic_policy", &|topic| {
                vec![
                    Item::Attr("arn".into(), topic, Mode::Raw),
                    Item::Attr("policy".into(), doc.clone(), Mode::Json),
                ]
            })
        }
        "AWS::SQS::QueuePolicy" => {
            let doc = get(&r.props, "PolicyDocument")
                .cloned()
                .unwrap_or(Val::Map(vec![]));
            per_target(r, "Queues", "aws_sqs_queue_policy", &|queue| {
                vec![
                    Item::Attr("queue_url".into(), queue, Mode::Raw),
                    Item::Attr("policy".into(), doc.clone(), Mode::Json),
                ]
            })
        }
        _ => return None,
    })
}
