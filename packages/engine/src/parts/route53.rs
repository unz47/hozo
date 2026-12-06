//! Route 53（DNS）。ホストゾーンを出す。線は、相手に独自ドメインを付ける。
//!
//! ホスト名は、相手の種類と論理 ID の番号で決める（図に欄がないため）。
//! 番号が 1 ならそのまま、ほかは番号を付ける（例：`api.example.com`、`api2.example.com`）。
//! CloudFront だけは、番号が 1 ならドメインそのもの（例：`example.com`）にする。
//!
//! CloudFront へ伝えること：`alias`（値はホスト名）。レコードは `cloudfront.rs` が出す。

use super::Part;
use crate::ir::{Group, Val, att, list, map, r, s};
use crate::model::Node;
use crate::wire::{Ctx, Out, Wire};

pub struct Def;

/// ドメインの欄。前後の空白と、最後の「.」を外す。空なら `None`。
fn domain(n: &Node) -> Option<String> {
    let text = n.text("domain").unwrap_or("example.com");
    let text = text.trim().trim_end_matches('.').to_ascii_lowercase();
    (!text.is_empty()).then_some(text)
}

/// 相手に割り当てるホスト名。`base` が空で番号が 1 なら、ドメインそのもの。
fn host(w: &Wire, domain: &str, base: &str, fallback: &str) -> String {
    let prefix = super::of(&w.dst.kind)
        .and_then(|p| p.prefix())
        .unwrap_or("");
    let tail = w.z.strip_prefix(prefix).unwrap_or("").to_ascii_lowercase();
    match (base, tail.as_str()) {
        ("", "" | "1") => domain.to_string(),
        ("", _) => format!("{fallback}{tail}.{domain}"),
        (_, "" | "1") => format!("{base}.{domain}"),
        _ => format!("{base}{tail}.{domain}"),
    }
}

/// 相手を指す、エイリアスの A レコード。
fn record(w: &Wire, name: &str, dns: Val, zone: Val) -> crate::ir::Resource {
    let props = map(vec![
        ("HostedZoneId", r(&w.a)),
        ("Name", s(name)),
        ("Type", s("A")),
        (
            "AliasTarget",
            map(vec![("DNSName", dns), ("HostedZoneId", zone)]),
        ),
    ]);
    w.resource("Record", "AWS::Route53::RecordSet", Group::Wiring, props)
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Zone")
    }

    /// ドメインが空のあいだは、ゾーンを出さない。
    fn emits(&self, _cx: &Ctx, n: &Node) -> bool {
        domain(n).is_some()
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let title = cx.title(&n.id);
        let Some(name) = domain(n) else {
            out.notice(
                "pending",
                if cx.en {
                    format!("\"{title}\" appears in the code once its domain is filled in.")
                } else {
                    format!("「{title}」は、ドメインを入れるとコードに出ます。")
                },
                // つないである線も、出るまではコードにならない
                [vec![n.id.clone()], cx.line_ids(n)].concat(),
            );
            return;
        };
        out.add(cx.part(n, "AWS::Route53::HostedZone", map(vec![("Name", s(&name))])));
    }

    fn outgoing(&self, cx: &Ctx, w: &Wire, out: &mut Out) {
        // ドメインが空のあいだは、ゾーンが出ないので、線も出さない
        let Some(domain) = domain(w.src) else { return };
        let (a, z) = (&w.a, &w.z);
        let line = &w.comment;
        // 同じドメインのゾーンが 2 つ、同じ相手につながっていると、同じホスト名を 2 回割り当てることになる
        let same = |n: &&Node| n.kind == "route53" && self::domain(n).as_ref() == Some(&domain);
        let sources = cx.lines_into(w.dst).into_iter();
        let first = sources.filter_map(|e| cx.node(&e.source)).find(same);
        if let Some(first) = first.filter(|n| n.id != w.src.id) {
            let used = cx.title(&first.id);
            out.notice(
                "pending",
                if cx.en {
                    format!(
                        "The line \"{line}\" is not in the code. \"{used}\" has the same domain ({domain}) and already gives this part its name. A name can be assigned only once."
                    )
                } else {
                    format!(
                        "「{line}」の線は、コードに出ません。同じドメイン（{domain}）の「{used}」が、同じ相手にすでに名前を割り当てているためです。同じ名前は、1 回しか割り当てられません。"
                    )
                },
                vec![w.edge.id.clone()],
            );
            return;
        }
        match w.dst.kind.as_str() {
            "cloudfront" => {
                let name = host(w, &domain, "", "cdn");
                w.tell(out, w.dst, "alias", s(&name), vec![]);
            }
            "apigw" => {
                // HTTP API にはエイリアスの宛先がないので、独自ドメインの設定（証明書が要る）をはさむ
                let name = host(w, &domain, "api", "");
                let cert = w.resource(
                    "Certificate",
                    "AWS::CertificateManager::Certificate",
                    Group::Wiring,
                    map(vec![
                        ("DomainName", s(&name)),
                        ("ValidationMethod", s("DNS")),
                        // 確認用のレコードを、このゾーンに自動で作らせる
                        (
                            "DomainValidationOptions",
                            list(vec![map(vec![
                                ("DomainName", s(&name)),
                                ("HostedZoneId", r(a)),
                            ])]),
                        ),
                    ]),
                );
                let cert_id = cert.id.clone();
                out.add(cert);
                let custom = w.resource(
                    "Domain",
                    "AWS::ApiGatewayV2::DomainName",
                    Group::Wiring,
                    map(vec![
                        ("DomainName", s(&name)),
                        (
                            "DomainNameConfigurations",
                            list(vec![map(vec![
                                ("CertificateArn", r(&cert_id)),
                                ("EndpointType", s("REGIONAL")),
                                ("SecurityPolicy", s("TLS_1_2")),
                            ])]),
                        ),
                    ]),
                );
                let custom_id = custom.id.clone();
                out.add(custom);
                out.add(w.resource(
                    "Mapping",
                    "AWS::ApiGatewayV2::ApiMapping",
                    Group::Wiring,
                    map(vec![
                        ("ApiId", r(z)),
                        ("DomainName", r(&custom_id)),
                        ("Stage", r(&format!("{z}Stage"))),
                    ]),
                ));
                out.add(record(
                    w,
                    &name,
                    att(&custom_id, "RegionalDomainName"),
                    att(&custom_id, "RegionalHostedZoneId"),
                ));
                out.notice(
                    "adjusted",
                    if cx.en {
                        format!(
                            "\"{line}\": assigned {name} and added a certificate ({cert_id}), which a custom domain needs. Creating the certificate does not finish until the name servers of {domain} point to this hosted zone."
                        )
                    } else {
                        format!(
                            "「{line}」：{name} を割り当て、証明書（{cert_id}）を足しました。独自ドメインには証明書が要るためです。証明書の作成は、{domain} のネームサーバーがこのゾーンを向くまで終わりません。"
                        )
                    },
                    vec![w.edge.id.clone()],
                );
            }
            "appsync" => {
                let name = host(w, &domain, "graphql", "");
                // AppSync の独自ドメインは CloudFront で配られるので、証明書は us-east-1 のものに限る。受け取る
                let param = w.id("CertificateArn");
                out.param(&param, map(vec![("Type", s("String"))]));
                let custom = w.resource(
                    "Domain",
                    "AWS::AppSync::DomainName",
                    Group::Wiring,
                    map(vec![("DomainName", s(&name)), ("CertificateArn", r(&param))]),
                );
                let custom_id = custom.id.clone();
                out.add(custom);
                out.add(w.resource(
                    "Association",
                    "AWS::AppSync::DomainNameApiAssociation",
                    Group::Wiring,
                    map(vec![
                        ("ApiId", att(z, "ApiId")),
                        ("DomainName", att(&custom_id, "DomainName")),
                    ]),
                ));
                out.add(record(
                    w,
                    &name,
                    att(&custom_id, "AppSyncDomainName"),
                    att(&custom_id, "HostedZoneId"),
                ));
                out.notice(
                    "adjusted",
                    if cx.en {
                        format!(
                            "\"{line}\": assigned {name}. Its certificate is taken through a parameter ({param}). A certificate for an AppSync custom domain must be created in us-east-1, so it cannot be written in a template used in other regions."
                        )
                    } else {
                        format!(
                            "「{line}」：{name} を割り当てました。証明書は、パラメータ（{param}）で受け取る形にしました。AppSync の独自ドメインの証明書は us-east-1 に作る必要があり、ほかのリージョンで使うテンプレートには書けないためです。"
                        )
                    },
                    vec![w.edge.id.clone()],
                );
            }
            "alb" => {
                // ロードバランサーは、エイリアスの宛先にできる。足すのはレコードだけ
                let name = host(w, &domain, "app", "");
                out.add(record(
                    w,
                    &name,
                    att(z, "DNSName"),
                    att(z, "CanonicalHostedZoneID"),
                ));
                out.notice(
                    "adjusted",
                    if cx.en {
                        format!(
                            "\"{line}\": assigned {name}, because the diagram has no field for the host name. The load balancer answers on HTTP only, so the name works with http:// and not with https://."
                        )
                    } else {
                        format!(
                            "「{line}」：{name} を割り当てました。図にホスト名の欄がないためです。ロードバランサーは HTTP だけで待ち受けるので、この名前は http:// では開けますが、https:// では開けません。"
                        )
                    },
                    vec![w.edge.id.clone()],
                );
            }
            "apprunner" => out.notice(
                "pending",
                if cx.en {
                    format!(
                        "The line \"{line}\" is not in the code. CloudFormation cannot set a custom domain on App Runner. Link the domain in the App Runner console after creating the service."
                    )
                } else {
                    format!(
                        "「{line}」の線は、コードに出ません。App Runner の独自ドメインは、CloudFormation では設定できないためです。作成のあと、App Runner のコンソールでドメインを関連付けてください。"
                    )
                },
                vec![w.edge.id.clone()],
            ),
            _ => {}
        }
    }
}
