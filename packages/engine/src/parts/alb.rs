//! ALB（ロードバランサー）。ロードバランサーと、HTTP（80 番）のリスナー（`{id}Listener`）を出す。
//! 線は、振り分け先（ECS・EC2・Lambda）ごとに、ターゲットグループ（`{alb}To{相手}TargetGroup`）を足す。
//!
//! 出る条件（`emits`）：
//! - 2 つのアベイラビリティゾーンのサブネットがある（同じ VPC に、同じ種類のサブネットが 2 つ）
//! - 向きが「インターネット向け」なら、パブリックのサブネットに置かれている
//! - 振り分け先が 1 つ以上ある（同じ VPC の ECS・EC2 か、Lambda）
//!
//! HTTPS のリスナーは出さない（証明書とホスト名が、図からは決まらないため）。
//! そのため、Cognito への線（この入口の認証）は、コードにせずにお知らせにとどめる（認証は HTTPS のリスナーでしか使えない）。
//!
//! 自分に伝えること：`target`（振り分け先。自分の線から。値はターゲットグループ（`!Ref`））。
//! ECS へ伝えること：`balancer`（`ecs.rs` の先頭を参照）。
//!
//! ほかの部品から参照できるもの：`!Ref {id}`（ARN）、`!GetAtt {id}.DNSName`・`.CanonicalHostedZoneID`、
//! `internet_facing`。

use super::{Part, ec2, ecs};
use crate::ir::{Group, Resource, Val, att, list, map, owned, r, s, sub};
use crate::model::{Edge, Node};
use crate::network;
use crate::wire::{Ctx, Out, Wire};

pub struct Def;

/// リスナーが待ち受けるポート（HTTP）。
const PORT: i64 = 80;

/// 項目「向き」が「インターネット向け」か。`cloudfront.rs` も使う（内部のものは、配信元にできない）。
pub fn internet_facing(n: &Node) -> bool {
    n.text("scheme") != Some("内部")
}

pub fn listener_id(lid: &str) -> String {
    format!("{lid}Listener")
}

/// 置かれた場所が、ロードバランサーを出せるものか。
fn fits(cx: &Ctx, n: &Node) -> bool {
    let Some(here) = network::place(cx, n) else {
        return false;
    };
    (here.public || !internet_facing(n)) && network::spread(cx, n).len() >= network::ZONES
}

/// `t` へ振り分けられるか。関数は、どこにあっても AWS の入口を通して呼ぶ。コンテナとサーバーは、同じ VPC の中にあること。
fn serves(cx: &Ctx, n: &Node, t: &Node) -> bool {
    if !cx.emits(t) {
        return false;
    }
    match t.kind.as_str() {
        "lambda" => true,
        "ecs" | "ec2" => {
            let (from, to) = (network::place(cx, n), network::place(cx, t));
            matches!((from, to), (Some(a), Some(z)) if a.vpc.id == z.vpc.id)
        }
        _ => false,
    }
}

/// 振り分け先への線（線の順）。最初のものが、リスナーの既定の振り分け先になる。
fn targets<'a>(cx: &Ctx<'a>, n: &Node) -> Vec<&'a Edge> {
    let all = cx.lines_from(n).into_iter();
    all.filter(|e| cx.node(&e.target).is_some_and(|t| serves(cx, n, t)))
        .collect()
}

/// 既定でない振り分け先に割り当てるパス。相手の論理 ID から作る（線を足したり消したりしても、ほかの相手のパスが変わらない）。
fn path(z: &str) -> String {
    format!("/{}", z.to_ascii_lowercase())
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("LoadBalancer")
    }

    fn emits(&self, cx: &Ctx, n: &Node) -> bool {
        fits(cx, n) && !targets(cx, n).is_empty()
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let Some(here) = network::place(cx, n) else {
            return network::notice_unplaced(cx, n, out);
        };
        let id = cx.lid(&n.id);
        let title = cx.title(&n.id);
        let public = internet_facing(n);
        // 出ないときは、つないである線（独自ドメイン、WAF、振り分け先）も出ない
        let ids = || [vec![n.id.clone()], cx.line_ids(n)].concat();
        if public && !here.public {
            out.notice(
                "pending",
                if cx.en {
                    format!(
                        "\"{title}\" is not in the code. An internet-facing load balancer must be in public subnets, and it is in a private one. Move it to a public subnet, or change its scheme to internal."
                    )
                } else {
                    format!(
                        "「{title}」は、コードに出していません。インターネット向けのロードバランサーは、パブリックのサブネットに置く必要がありますが、プライベートのサブネットにあるためです。パブリックのサブネットに移すか、向きを「内部」にしてください。"
                    )
                },
                ids(),
            );
            return;
        }
        let subnets = network::spread(cx, n);
        if subnets.len() < network::ZONES {
            return network::notice_one_zone(cx, n, out);
        }
        let found = cx.facts(n, "target");
        if found.is_empty() {
            out.notice(
                "pending",
                if cx.en {
                    format!(
                        "\"{title}\" appears in the code once it is connected to something to forward to (ECS or EC2 in the same VPC, or Lambda). A load balancer with nothing behind it cannot answer any request."
                    )
                } else {
                    format!(
                        "「{title}」は、振り分け先（同じ VPC の ECS・EC2 か、Lambda）につなぐとコードに出ます。振り分け先のないロードバランサーは、リクエストに答えられないためです。"
                    )
                },
                ids(),
            );
            return;
        }
        let listener = listener_id(id);
        let group = network::security_group(cx, n, out);

        let mut p = vec![
            ("Type", s("application")),
            (
                "Scheme",
                s(if public {
                    "internet-facing"
                } else {
                    "internal"
                }),
            ),
            ("Subnets", list(subnets.iter().map(|id| r(id)).collect())),
        ];
        if let Some(group) = group {
            p.push(("SecurityGroups", list(vec![group])));
        }
        let mut balancer = cx.part(n, "AWS::ElasticLoadBalancingV2::LoadBalancer", map(p));
        if public {
            // インターネット向けは、インターネットゲートウェイが VPC に付いてからでないと作れない
            balancer = balancer.after(vec![format!("{}GatewayAttachment", here.vpc_id)]);
        }
        out.add(balancer);

        // リスナー。既定の振り分け先は、最初につないだ相手
        let first = found[0];
        let action = map(vec![
            ("Type", s("forward")),
            ("TargetGroupArn", first.value.clone()),
        ]);
        out.add(Resource::new(
            &listener,
            "AWS::ElasticLoadBalancingV2::Listener",
            Group::Part,
            &n.id,
            &if cx.en {
                format!("Listener of {title} (HTTP)")
            } else {
                format!("{title} のリスナー（HTTP）")
            },
            map(vec![
                ("LoadBalancerArn", r(id)),
                ("Port", Val::Num(PORT)),
                ("Protocol", s("HTTP")),
                ("DefaultActions", list(vec![owned(&first.edge, action)])),
            ]),
        ));

        // 入口。線ではないので、ここで自分のグループに穴をあける
        let from = if public {
            s("0.0.0.0/0")
        } else {
            att(&here.vpc_id, "CidrBlock")
        };
        out.add(Resource::new(
            &format!("{id}HttpIngress"),
            "AWS::EC2::SecurityGroupIngress",
            Group::Permission,
            &n.id,
            &if cx.en {
                format!("Way in to {title}")
            } else {
                format!("{title} の入口")
            },
            map(vec![
                (
                    "GroupId",
                    att(&network::security_group_id(cx, n), "GroupId"),
                ),
                ("CidrIp", from),
                ("IpProtocol", s("tcp")),
                ("FromPort", Val::Num(PORT)),
                ("ToPort", Val::Num(PORT)),
                (
                    "Description",
                    s(if public {
                        "HTTP from anywhere"
                    } else {
                        "HTTP from inside the VPC"
                    }),
                ),
            ]),
        ));
        let vpc = cx.title(&here.vpc.id);
        out.notice(
            "adjusted",
            match (cx.en, public) {
                (true, true) => format!(
                    "\"{title}\" is internet-facing, so anyone can reach it on port {PORT} (HTTP). It has no HTTPS listener, because the certificate and host name it needs are not in the diagram. Before sending anything private through it, add a certificate and change the listener to HTTPS (port 443)."
                ),
                (false, true) => format!(
                    "「{title}」はインターネット向けなので、{PORT} 番ポート（HTTP）に、だれでも届きます。HTTPS のリスナーは出していません。必要な証明書とホスト名が、図からは決まらないためです。大事な内容を流す前に、証明書を用意して、リスナーを HTTPS（443 番）に書きかえてください。"
                ),
                (true, false) => format!(
                    "\"{title}\" is internal, so port {PORT} (HTTP) is open only to addresses inside \"{vpc}\". It has no HTTPS listener, because the certificate and host name it needs are not in the diagram."
                ),
                (false, false) => format!(
                    "「{title}」は内部向けなので、{PORT} 番ポート（HTTP）を、「{vpc}」の中のアドレスにだけ開けました。HTTPS のリスナーは出していません。必要な証明書とホスト名が、図からは決まらないためです。"
                ),
            },
            vec![n.id.clone()],
        );

        if found.len() > 1 {
            let name = |node: &str| cx.title(node);
            let main = name(&first.other_node);
            let rest: Vec<String> = found[1..]
                .iter()
                .map(|f| {
                    let (p, t) = (path(&f.other), name(&f.other_node));
                    if cx.en {
                        format!("{p}/* goes to \"{t}\"")
                    } else {
                        format!("{p}/* は「{t}」")
                    }
                })
                .collect();
            let mut ids = vec![n.id.clone()];
            ids.extend(found.iter().map(|f| f.edge.clone()));
            out.notice(
                "adjusted",
                if cx.en {
                    format!(
                        "Split what \"{title}\" forwards to by path: \"{main}\" is the default, {}. The diagram does not say which path goes where.",
                        rest.join(", ")
                    )
                } else {
                    format!(
                        "「{title}」の振り分け先を、パスで分けました（既定は「{main}」、{}）。図にパスの指定がないためです。",
                        rest.join("、")
                    )
                },
                ids,
            );
        }
    }

    fn outgoing(&self, cx: &Ctx, w: &Wire, out: &mut Out) {
        let (a, z) = (&w.a, &w.z);
        let line = &w.comment;
        if w.dst.kind == "cognito" {
            // ロードバランサーが出ないときは、そちらのお知らせに、この線も入っている
            if cx.emits(w.src) {
                out.notice(
                    "pending",
                    if cx.en {
                        format!(
                            "The line \"{line}\" is not in the code. Sign-in at a load balancer works only on an HTTPS listener, which needs a certificate and a host name, and it also needs a domain and an app client with a secret on the user pool. None of these are in the diagram."
                        )
                    } else {
                        format!(
                            "「{line}」の線は、コードに出していません。ロードバランサーでの認証は HTTPS のリスナーでしか使えず、証明書とホスト名が要ります。ユーザープールの側にも、ドメインと、シークレット付きのアプリクライアントが要ります。どれも、図からは決まらないためです。"
                        )
                    },
                    vec![w.edge.id.clone()],
                );
            }
            return;
        }
        if !matches!(w.dst.kind.as_str(), "ecs" | "ec2" | "lambda") || !cx.emits(w.src) {
            return;
        }
        let Some(here) = network::place(cx, w.src) else {
            return;
        };
        let typ = "AWS::ElasticLoadBalancingV2::TargetGroup";
        let group = match w.dst.kind.as_str() {
            "lambda" => {
                // ターゲットグループの ARN は作るまで決まらず、ターゲットグループは、この許可を待つ。
                // ARN で絞ると待ちあいになるので、このアカウントのターゲットグループ、までで絞る
                let source = "arn:${AWS::Partition}:elasticloadbalancing:${AWS::Region}:${AWS::AccountId}:targetgroup/*";
                let props = map(vec![
                    ("Action", s("lambda:InvokeFunction")),
                    ("FunctionName", att(z, "Arn")),
                    ("Principal", s("elasticloadbalancing.amazonaws.com")),
                    ("SourceArn", sub(source)),
                ]);
                let res = w.resource(
                    "Permission",
                    "AWS::Lambda::Permission",
                    Group::Permission,
                    props,
                );
                let permission = res.id.clone();
                out.add(res);
                w.permit(
                    out,
                    w.src,
                    vec!["invoke"],
                    &["lambda:InvokeFunction"],
                    &permission,
                );
                let props = map(vec![
                    ("TargetType", s("lambda")),
                    ("Targets", list(vec![map(vec![("Id", att(z, "Arn"))])])),
                ]);
                w.resource("TargetGroup", typ, Group::Wiring, props)
                    .after(vec![permission])
            }
            kind => {
                let port = if kind == "ecs" { ecs::PORT } else { ec2::PORT };
                // 相手のグループに、ロードバランサーのグループからの内向きを足す
                if let Err(why) = network::open(cx, w, out, port) {
                    return network::notice_blocked(cx, w, out, why);
                }
                let mut p = vec![
                    ("VpcId", r(&here.vpc_id)),
                    ("Protocol", s("HTTP")),
                    ("Port", Val::Num(port)),
                ];
                if kind == "ecs" {
                    // Fargate のタスクは、IP アドレスで登録する（登録は、サービスがする）
                    p.push(("TargetType", s("ip")));
                } else {
                    p.push(("TargetType", s("instance")));
                    let all = ec2::instance_ids(cx, w.dst).into_iter();
                    let items = all.map(|id| map(vec![("Id", r(&id))])).collect();
                    p.push(("Targets", list(items)));
                }
                w.resource("TargetGroup", typ, Group::Wiring, map(p))
            }
        };
        let group_id = group.id.clone();
        out.add(group);
        w.tell(out, w.src, "target", r(&group_id), vec![]);

        // 最初の振り分け先は、リスナーの既定になる。2 つめからは、パスで分けるルールにする
        let listener = listener_id(a);
        let order = targets(cx, w.src);
        let at = order.iter().position(|e| e.id == w.edge.id).unwrap_or(0);
        let via = if at == 0 {
            listener
        } else {
            let base = path(z);
            let paths = vec![s(&base), s(&format!("{base}/*"))];
            let props = map(vec![
                ("ListenerArn", r(&listener)),
                ("Priority", Val::Num(at as i64)),
                (
                    "Conditions",
                    list(vec![map(vec![
                        ("Field", s("path-pattern")),
                        ("PathPatternConfig", map(vec![("Values", list(paths))])),
                    ])]),
                ),
                (
                    "Actions",
                    list(vec![map(vec![
                        ("Type", s("forward")),
                        ("TargetGroupArn", r(&group_id)),
                    ])]),
                ),
            ]);
            let rule = "AWS::ElasticLoadBalancingV2::ListenerRule";
            let res = w.resource("Rule", rule, Group::Wiring, props);
            let id = res.id.clone();
            out.add(res);
            id
        };
        if w.dst.kind == "ecs" {
            w.tell(out, w.dst, "balancer", r(&group_id), vec![via]);
        }
    }
}
