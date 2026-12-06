//! WAF（ファイアウォール）。Web ACL を出す。
//!
//! CloudFront に付ける ACL（スコープ CLOUDFRONT、us-east-1 にしか作れない）と、
//! それ以外に付ける ACL（スコープ REGIONAL）は別物で、1 つの ACL を両方には付けられない。
//! 両方につないであるときは、ACL を 2 つ出す。
//!
//! 自分に伝えること：`attach`（付ける相手。自分の線から。値は `cloudfront` か `regional`）。

use super::Part;
use super::kinesis::first_source;
use crate::ir::{Group, Resource, Val, att, list, map, r, s};
use crate::model::Node;
use crate::wire::{Ctx, Out, Wire};

pub struct Def;

/// 「標準のルール」で入れる、AWS が用意しているルールのまとまり。
const MANAGED: [&str; 3] = [
    "AWSManagedRulesCommonRuleSet",
    "AWSManagedRulesKnownBadInputsRuleSet",
    "AWSManagedRulesAmazonIpReputationList",
];

/// 付ける相手の種類（CloudFront があるか、それ以外があるか）。
/// 配信元がなくてコードに出ない CloudFront への線は届かないので、数に入らない。
fn targets(cx: &Ctx, n: &Node) -> (bool, bool) {
    let attached = cx.facts(n, "attach");
    let has = |scope: &str| attached.iter().any(|f| f.value == s(scope));
    (has("cloudfront"), has("regional"))
}

/// CloudFront に付ける ACL の論理 ID。`cloudfront.rs` が使う。
/// ほかの種類にもつないであるときは、CloudFront 用を別に出すので、ID が変わる。
pub fn global_acl(cx: &Ctx, n: &Node) -> String {
    let id = cx.lid(&n.id);
    if targets(cx, n).1 {
        format!("{id}Cloudfront")
    } else {
        id.to_string()
    }
}

fn visibility(metric: &str) -> Val {
    map(vec![
        ("SampledRequestsEnabled", Val::Bool(true)),
        ("CloudWatchMetricsEnabled", Val::Bool(true)),
        ("MetricName", s(metric)),
    ])
}

fn acl(n: &Node, id: &str, scope: &str) -> Val {
    let mut p = vec![
        ("Scope", s(scope)),
        // ルールに当たらなかったものは通す
        ("DefaultAction", map(vec![("Allow", map(vec![]))])),
        ("VisibilityConfig", visibility(id)),
    ];
    if n.flag("managed", true) {
        let rules = MANAGED.iter().enumerate().map(|(i, name)| {
            let group = map(vec![("VendorName", s("AWS")), ("Name", s(name))]);
            map(vec![
                ("Name", s(name)),
                ("Priority", Val::Num(i as i64)),
                // まとまりの中のルールが決めたとおりに扱う
                ("OverrideAction", map(vec![("None", map(vec![]))])),
                ("Statement", map(vec![("ManagedRuleGroupStatement", group)])),
                ("VisibilityConfig", visibility(&format!("{id}{name}"))),
            ])
        });
        p.push(("Rules", list(rules.collect())));
    }
    map(p)
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("WebAcl")
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let id = cx.lid(&n.id);
        let title = cx.title(&n.id);
        let (global, regional) = targets(cx, n);
        let typ = "AWS::WAFv2::WebACL";
        if !global {
            out.add(cx.part(n, typ, acl(n, id, "REGIONAL")));
            return;
        }
        if !regional {
            out.add(cx.part(n, typ, acl(n, id, "CLOUDFRONT")));
            out.notice(
                "adjusted",
                if cx.en {
                    format!(
                        "\"{title}\" is made for CloudFront (scope CLOUDFRONT). Use this template in us-east-1: a web ACL for CloudFront can only be created there."
                    )
                } else {
                    format!(
                        "「{title}」は CloudFront 用（スコープ CLOUDFRONT）にしました。CloudFront 用の WAF は us-east-1 にしか作れないので、このテンプレートは us-east-1 で使ってください。"
                    )
                },
                vec![n.id.clone()],
            );
            return;
        }
        let second = global_acl(cx, n);
        out.add(cx.part(n, typ, acl(n, id, "REGIONAL")));
        let comment = if cx.en {
            format!("{title} for CloudFront")
        } else {
            format!("{title}（CloudFront 用）")
        };
        out.add(Resource::new(
            &second,
            typ,
            Group::Part,
            &n.id,
            &comment,
            acl(n, &second, "CLOUDFRONT"),
        ));
        out.notice(
            "adjusted",
            if cx.en {
                format!(
                    "Split \"{title}\" into two web ACLs ({id} and {second}). One attached to CloudFront cannot be attached to other kinds of resources. Use this template in us-east-1: a web ACL for CloudFront can only be created there."
                )
            } else {
                format!(
                    "「{title}」を 2 つに分けました（{id} と、CloudFront 用の {second}）。CloudFront に付けた WAF は、ほかの種類には付けられないためです。CloudFront 用は us-east-1 にしか作れないので、このテンプレートは us-east-1 で使ってください。"
                )
            },
            vec![n.id.clone()],
        );
    }

    fn outgoing(&self, cx: &Ctx, w: &Wire, out: &mut Out) {
        // 1 つの相手に付けられる WAF は 1 つだけ。2 つめを付けると、前のものが外れるか、作成に失敗する
        let first = first_source(cx, w.dst, "waf").map_or(w.src, |n| n);
        if matches!(w.dst.kind.as_str(), "cloudfront" | "appsync" | "alb") && first.id != w.src.id {
            let (line, to, used) = (&w.comment, cx.title(&w.dst.id), cx.title(&first.id));
            out.notice(
                "pending",
                if cx.en {
                    format!(
                        "The line \"{line}\" is not in the code. \"{to}\" can have only one web ACL, and \"{used}\" is attached."
                    )
                } else {
                    format!(
                        "「{line}」の線は、コードに出ません。「{to}」に付けられる WAF は 1 つだけのためです。「{used}」を付けています。"
                    )
                },
                vec![w.edge.id.clone()],
            );
            return;
        }
        match w.dst.kind.as_str() {
            "cloudfront" => {
                // CloudFront には、ディストリビューションの設定で付ける（関連付けのリソースは使えない）
                w.tell(out, w.src, "attach", s("cloudfront"), vec![]);
                w.tell(out, w.dst, "waf", s(""), vec![]);
            }
            "appsync" => {
                w.tell(out, w.src, "attach", s("regional"), vec![]);
                let props = map(vec![
                    ("ResourceArn", att(&w.z, "Arn")),
                    ("WebACLArn", att(&w.a, "Arn")),
                ]);
                out.add(w.resource(
                    "Association",
                    "AWS::WAFv2::WebACLAssociation",
                    Group::Wiring,
                    props,
                ));
            }
            "alb" => {
                w.tell(out, w.src, "attach", s("regional"), vec![]);
                let props = map(vec![
                    // ロードバランサーは、`!Ref` が ARN になる
                    ("ResourceArn", r(&w.z)),
                    ("WebACLArn", att(&w.a, "Arn")),
                ]);
                out.add(w.resource(
                    "Association",
                    "AWS::WAFv2::WebACLAssociation",
                    Group::Wiring,
                    props,
                ));
            }
            "apigw" => {
                // WAF を付けられるのは REST API だけ。この部品は HTTP API として出るので、付けられない
                let line = &w.comment;
                out.notice(
                    "pending",
                    if cx.en {
                        format!(
                            "The line \"{line}\" is not in the code. AWS WAF cannot be attached to an HTTP API. Put CloudFront in front of the API and connect the WAF to it instead."
                        )
                    } else {
                        format!(
                            "「{line}」の線は、コードに出ません。WAF は HTTP API には付けられないためです。API の手前に CloudFront を置いて、WAF は CloudFront につないでください。"
                        )
                    },
                    vec![w.edge.id.clone()],
                );
            }
            _ => {}
        }
    }
}
