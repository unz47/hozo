//! CloudFront（配信）。配信元（S3、API Gateway、インターネット向けの ALB）につなぐと、ディストリビューションを出す。
//!
//! 自分に伝えること：
//! - `origin`：配信元（自分の線から。値は、S3 なら OAC の ID、それ以外は使わない）
//! - `waf`：付ける WAF（`waf.rs` から。値は使わず、相手の部品から ACL を引く）
//! - `alias`：独自ドメイン（`route53.rs` から。値はホスト名、相手はゾーン）

use super::{Part, alb, waf};
use crate::ir::{Group, Resource, Val, att, list, map, owned, r, s, sub};
use crate::model::Node;
use crate::wire::{Ctx, Out, Wire};

pub struct Def;

/// CloudFront のエイリアス先に使う、決まったホストゾーン ID（全リージョン共通）。
const ALIAS_ZONE: &str = "Z2FDTNDATAQYW2";

// AWS が用意しているポリシーの ID（全アカウント共通）
/// CachingOptimized：静的なファイル向け。
const CACHE_OPTIMIZED: &str = "658327ea-f89d-4fab-a63d-7e88639e58f6";
/// CachingDisabled：API 向け。応答をためない。
const CACHE_DISABLED: &str = "4135ea2d-6df8-44a3-9df3-4b5a84be39ad";
/// AllViewerExceptHostHeader：Host 以外をそのまま渡す。API Gateway は Host が自分のものでないと受けつけない。
const FORWARD_EXCEPT_HOST: &str = "b689b0a8-53d0-40ab-baf2-68738e2966ac";

/// 配信元にできる部品か。ロードバランサーは、インターネット向けのものだけ（内部のものには、CloudFront から届かない）。
fn is_origin(n: &Node) -> bool {
    matches!(n.kind.as_str(), "s3" | "apigw") || (n.kind == "alb" && alb::internet_facing(n))
}

/// 配信元ごとの、振り分けの設定。`path` がなければ既定のもの。
fn behavior(kind: &str, origin: &str, viewer: &str, path: Option<&str>) -> Val {
    let mut p = Vec::new();
    if let Some(path) = path {
        p.push(("PathPattern", s(path)));
    }
    p.push(("TargetOriginId", s(origin)));
    p.push(("ViewerProtocolPolicy", s(viewer)));
    if kind == "s3" {
        p.push(("CachePolicyId", s(CACHE_OPTIMIZED)));
        p.push(("Compress", Val::Bool(true)));
    } else {
        let methods = ["GET", "HEAD", "OPTIONS", "PUT", "PATCH", "POST", "DELETE"];
        p.push(("AllowedMethods", list(methods.map(s).to_vec())));
        p.push(("CachePolicyId", s(CACHE_DISABLED)));
        p.push(("OriginRequestPolicyId", s(FORWARD_EXCEPT_HOST)));
    }
    map(p)
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Distribution")
    }

    /// 配信元があるか。ないあいだは、ディストリビューションを出さない。
    fn emits(&self, cx: &Ctx, n: &Node) -> bool {
        let mut targets = cx.lines_from(n).into_iter();
        targets.any(|e| {
            cx.node(&e.target)
                .is_some_and(|t| is_origin(t) && cx.emits(t))
        })
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let id = cx.lid(&n.id);
        let title = cx.title(&n.id);
        let origins = cx.facts(n, "origin");
        let aliases = cx.facts(n, "alias");
        if origins.is_empty() {
            // 配信元のないディストリビューションは作れない。つないである独自ドメインや WAF の線も出ない
            let ids = [vec![n.id.clone()], cx.line_ids(n)].concat();
            out.notice(
                "pending",
                if cx.en {
                    format!(
                        "\"{title}\" appears in the code once it is connected to an origin (S3, API Gateway, or an internet-facing load balancer). A distribution cannot be created without one."
                    )
                } else {
                    format!(
                        "「{title}」は、配信元（S3、API Gateway、インターネット向けのロードバランサーのどれか）につなぐとコードに出ます。配信元のない CloudFront は作れないためです。"
                    )
                },
                ids,
            );
            return;
        }
        let kind = |node: &str| cx.node(node).map_or("", |o| o.kind.as_str());
        let viewer = if n.flag("https", true) {
            "redirect-to-https"
        } else {
            "allow-all"
        };

        let items: Vec<Val> = origins
            .iter()
            .map(|f| {
                let origin = if kind(&f.other_node) == "s3" {
                    map(vec![
                        ("Id", s(&f.other)),
                        ("DomainName", att(&f.other, "RegionalDomainName")),
                        ("OriginAccessControlId", f.value.clone()),
                        // OAC を使うときも、この欄は空で置く決まり
                        ("S3OriginConfig", map(vec![("OriginAccessIdentity", s(""))])),
                    ])
                } else if kind(&f.other_node) == "alb" {
                    map(vec![
                        ("Id", s(&f.other)),
                        ("DomainName", att(&f.other, "DNSName")),
                        (
                            "CustomOriginConfig",
                            // ロードバランサーのリスナーは HTTP だけ
                            map(vec![("OriginProtocolPolicy", s("http-only"))]),
                        ),
                    ])
                } else {
                    let host = format!(
                        "${{{}}}.execute-api.${{AWS::Region}}.${{AWS::URLSuffix}}",
                        f.other
                    );
                    map(vec![
                        ("Id", s(&f.other)),
                        ("DomainName", sub(&host)),
                        (
                            "CustomOriginConfig",
                            map(vec![
                                ("OriginProtocolPolicy", s("https-only")),
                                ("OriginSSLProtocols", list(vec![s("TLSv1.2")])),
                            ]),
                        ),
                    ])
                };
                owned(&f.edge, origin)
            })
            .collect();

        // 既定の配信元は、最初の S3（なければ最初の線）。残りはパスで分ける
        let first = origins
            .iter()
            .position(|f| kind(&f.other_node) == "s3")
            .unwrap_or(0);
        let main = origins[first];
        let (mut apis, mut buckets, mut balancers) = (0, 0, 0);
        let mut routes = Vec::new();
        let mut paths = Vec::new();
        for f in origins.iter().filter(|f| f.edge != main.edge) {
            let k = kind(&f.other_node);
            let (base, count) = match k {
                "s3" => ("assets", &mut buckets),
                "alb" => ("app", &mut balancers),
                _ => ("api", &mut apis),
            };
            *count += 1;
            let path = if *count == 1 {
                format!("/{base}/*")
            } else {
                format!("/{base}{count}/*")
            };
            routes.push(owned(&f.edge, behavior(k, &f.other, viewer, Some(&path))));
            paths.push((path, cx.title(&f.other_node)));
        }
        if !paths.is_empty() {
            let main_title = cx.title(&main.other_node);
            let mut ids = vec![n.id.clone()];
            ids.extend(origins.iter().map(|f| f.edge.clone()));
            let text = if cx.en {
                let rest: Vec<String> = paths
                    .iter()
                    .map(|(p, t)| format!("{p} goes to \"{t}\""))
                    .collect();
                format!(
                    "Split the origins of \"{title}\" by path: \"{main_title}\" is the default, {}. The diagram does not say which path goes where.",
                    rest.join(", ")
                )
            } else {
                let rest: Vec<String> = paths
                    .iter()
                    .map(|(p, t)| format!("{p} は「{t}」"))
                    .collect();
                format!(
                    "「{title}」の配信元を、パスで分けました（既定は「{main_title}」、{}）。図にパスの指定がないためです。",
                    rest.join("、")
                )
            };
            out.notice("adjusted", text, ids);
        }

        let price = match n.text("price") {
            Some("北米・欧州") => "PriceClass_100",
            Some("北米・欧州・アジア") => "PriceClass_200",
            _ => "PriceClass_All",
        };
        let main_kind = kind(&main.other_node);
        let mut p = vec![
            ("Enabled", Val::Bool(true)),
            ("HttpVersion", s("http2")),
            ("PriceClass", s(price)),
        ];
        if main_kind == "s3" {
            p.push(("DefaultRootObject", s("index.html")));
        }
        if !aliases.is_empty() {
            // CloudFront の証明書は us-east-1 にしか置けない。ほかのリージョンで使うテンプレートには書けないので、受け取る
            let param = format!("{id}CertificateArn");
            out.param(&param, map(vec![("Type", s("String"))]));
            let hosts: Vec<&str> = aliases
                .iter()
                .filter_map(|f| match &f.value {
                    Val::Str(host) => Some(host.as_str()),
                    _ => None,
                })
                .collect();
            let mut ids = vec![n.id.clone()];
            ids.extend(aliases.iter().map(|f| f.edge.clone()));
            out.notice(
                "adjusted",
                if cx.en {
                    format!(
                        "The certificate for \"{title}\" is taken through a parameter ({param}). A certificate for CloudFront must be created in us-east-1, so it cannot be written in a template used in other regions. Pass one that covers {}.",
                        hosts.join(", ")
                    )
                } else {
                    format!(
                        "「{title}」の証明書は、パラメータ（{param}）で受け取る形にしました。CloudFront の証明書は us-east-1 に作る必要があり、ほかのリージョンで使うテンプレートには書けないためです。{} を含む証明書を渡してください。",
                        hosts.join("、")
                    )
                },
                ids,
            );
            let names = aliases
                .iter()
                .map(|f| owned(&f.edge, f.value.clone()))
                .collect();
            p.push(("Aliases", list(names)));
            p.push((
                "ViewerCertificate",
                map(vec![
                    ("AcmCertificateArn", r(&param)),
                    ("SslSupportMethod", s("sni-only")),
                    ("MinimumProtocolVersion", s("TLSv1.2_2021")),
                ]),
            ));
        }
        if let Some(f) = cx.facts(n, "waf").first()
            && let Some(acl) = cx.node(&f.other_node)
        {
            p.push((
                "WebACLId",
                owned(&f.edge, att(&waf::global_acl(cx, acl), "Arn")),
            ));
        }
        p.push(("Origins", list(items)));
        p.push((
            "DefaultCacheBehavior",
            behavior(main_kind, &main.other, viewer, None),
        ));
        if !routes.is_empty() {
            p.push(("CacheBehaviors", list(routes)));
        }
        out.add(cx.part(
            n,
            "AWS::CloudFront::Distribution",
            map(vec![("DistributionConfig", map(p))]),
        ));

        // 独自ドメインのレコード。ディストリビューションが出るときにだけ出したいので、ここで出す
        for f in aliases {
            let props = map(vec![
                ("HostedZoneId", r(&f.other)),
                ("Name", f.value.clone()),
                ("Type", s("A")),
                (
                    "AliasTarget",
                    map(vec![
                        ("DNSName", att(id, "DomainName")),
                        ("HostedZoneId", s(ALIAS_ZONE)),
                    ]),
                ),
            ]);
            out.add(Resource::new(
                &format!("{}To{id}Record", f.other),
                "AWS::Route53::RecordSet",
                Group::Wiring,
                &f.edge,
                &format!("{} → {title}", cx.title(&f.other_node)),
                props,
            ));
        }
    }

    fn outgoing(&self, cx: &Ctx, w: &Wire, out: &mut Out) {
        let (a, z) = (&w.a, &w.z);
        match w.dst.kind.as_str() {
            "s3" => {
                // バケットは公開しない。OAC で署名したリクエストだけを、バケットポリシーで通す
                let oac = w.resource(
                    "Oac",
                    "AWS::CloudFront::OriginAccessControl",
                    Group::Wiring,
                    map(vec![(
                        "OriginAccessControlConfig",
                        map(vec![
                            // 名前はアカウントの中で重ならないこと（64 文字まで）
                            ("Name", sub(&format!("${{AWS::StackName}}-{a}To{z}"))),
                            ("OriginAccessControlOriginType", s("s3")),
                            ("SigningBehavior", s("always")),
                            ("SigningProtocol", s("sigv4")),
                        ]),
                    )]),
                );
                let oac_id = oac.id.clone();
                out.add(oac);
                let source = format!(
                    "arn:${{AWS::Partition}}:cloudfront::${{AWS::AccountId}}:distribution/${{{a}}}"
                );
                let st = map(vec![
                    ("Effect", s("Allow")),
                    (
                        "Principal",
                        map(vec![("Service", s("cloudfront.amazonaws.com"))]),
                    ),
                    ("Action", s("s3:GetObject")),
                    ("Resource", sub(&format!("${{{z}.Arn}}/*"))),
                    // このディストリビューションからだけ
                    (
                        "Condition",
                        map(vec![(
                            "StringEquals",
                            map(vec![("AWS:SourceArn", sub(&source))]),
                        )]),
                    ),
                ]);
                // 許可はバケットの側で 1 つにまとめて出す
                w.allow(out, w.dst, w.src, vec!["read"], &["s3:GetObject"], st);
                w.tell(out, w.src, "origin", att(&oac_id, "Id"), vec![]);
            }
            // API は自分の入口を持っているので、足すのは配信元の設定だけ
            "apigw" => w.tell(out, w.src, "origin", s(""), vec![]),
            "alb" => {
                let line = &w.comment;
                if !alb::internet_facing(w.dst) {
                    out.notice(
                        "pending",
                        if cx.en {
                            format!(
                                "The line \"{line}\" is not in the code. CloudFront reaches its origins over the internet, and an internal load balancer cannot be reached that way. Change the scheme of the load balancer to internet-facing."
                            )
                        } else {
                            format!(
                                "「{line}」の線は、コードに出していません。CloudFront はインターネットを通って配信元へ届くので、内部向けのロードバランサーには届かないためです。ロードバランサーの向きを「インターネット向け」にしてください。"
                            )
                        },
                        vec![w.edge.id.clone()],
                    );
                    return;
                }
                w.tell(out, w.src, "origin", s(""), vec![]);
                out.notice(
                    "adjusted",
                    if cx.en {
                        format!(
                            "\"{line}\": CloudFront talks to the load balancer over HTTP, because the load balancer has no HTTPS listener. The load balancer can also be reached directly, without going through CloudFront."
                        )
                    } else {
                        format!(
                            "「{line}」：CloudFront からロードバランサーまでは、HTTP でつなぎました。ロードバランサーに HTTPS のリスナーがないためです。ロードバランサーには、CloudFront を通さずに、じかに届くこともできます。"
                        )
                    },
                    vec![w.edge.id.clone()],
                );
            }
            _ => {}
        }
    }
}
