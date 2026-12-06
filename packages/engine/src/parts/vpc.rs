//! VPC（ネットワークの箱）。VPC と、パブリックのサブネットがあれば、外への出入り口（インターネットゲートウェイと経路）を出す。
//!
//! ほかの部品は、`network::place` で VPC の論理 ID を引く（`!Ref {id}` が VPC の ID）。
//! 中の割りふり（サブネットのゾーンと CIDR、NAT ゲートウェイ）は `network::layout` が決める。
//! 図にないのに足したものは、VPC ごとに 1 件のお知らせにまとめて、ここで出す。

use super::Part;
use crate::ir::{Group, Resource, Val, map, r, s};
use crate::model::Node;
use crate::network::{self, Why};
use crate::wire::{Ctx, Out};

pub struct Def;

/// インターネットゲートウェイを VPC に付けるリソースの論理 ID。外への経路と Elastic IP は、これを待つ。
pub(crate) fn attachment_id(vpc: &str) -> String {
    format!("{vpc}GatewayAttachment")
}

/// パブリックのサブネットが使うルートテーブルの論理 ID。
pub(crate) fn public_table_id(vpc: &str) -> String {
    format!("{vpc}PublicRouteTable")
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Vpc")
    }

    /// CIDR を読めないあいだは出ない。
    fn emits(&self, cx: &Ctx, n: &Node) -> bool {
        cx.node(&n.id)
            .is_some_and(|n| network::layout(cx, n).range.is_some())
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let Some(n) = cx.node(&n.id) else { return };
        let (id, title) = (cx.lid(&n.id), cx.title(&n.id));
        let lay = network::layout(cx, n);
        let Some(range) = lay.range else {
            let cidr = n.text("cidr").unwrap_or("").trim();
            out.notice(
                "pending",
                if cx.en {
                    format!(
                        "\"{title}\" is not in the code, because its CIDR \"{cidr}\" cannot be used. Write it like 10.0.0.0/16, with a size from /16 to /28. Until then, the parts inside are not connected to a VPC."
                    )
                } else {
                    format!(
                        "「{title}」は、コードに出していません。CIDR「{cidr}」を使えないためです。10.0.0.0/16 のように、/16 から /28 の大きさで書いてください。それまで、中の部品は VPC につながりません。"
                    )
                },
                network::ids_inside(cx, n),
            );
            return;
        };
        let props = map(vec![
            ("CidrBlock", s(&range.to_string())),
            // 中のデータベースなどを、名前で引けるようにする
            ("EnableDnsSupport", Val::Bool(true)),
            ("EnableDnsHostnames", Val::Bool(true)),
        ]);
        out.add(cx.part(n, "AWS::EC2::VPC", props));

        let public = lay.slots.iter().any(|s| s.public);
        if public {
            let (gateway, attach, table) = (
                format!("{id}InternetGateway"),
                attachment_id(id),
                public_table_id(id),
            );
            let comment = |ja: &str, en: &str| {
                if cx.en {
                    format!("{title}: {en}")
                } else {
                    format!("{title} の{ja}")
                }
            };
            let part = |id: &str, typ, text: String, props| {
                Resource::new(id, typ, Group::Part, &n.id, &text, props)
            };
            out.add(part(
                &gateway,
                "AWS::EC2::InternetGateway",
                comment("インターネットゲートウェイ", "internet gateway"),
                map(vec![]),
            ));
            out.add(part(
                &attach,
                "AWS::EC2::VPCGatewayAttachment",
                comment(
                    "インターネットゲートウェイを付ける",
                    "attach the internet gateway",
                ),
                map(vec![("VpcId", r(id)), ("InternetGatewayId", r(&gateway))]),
            ));
            out.add(part(
                &table,
                "AWS::EC2::RouteTable",
                comment(
                    "パブリックのサブネットのルートテーブル",
                    "route table for public subnets",
                ),
                map(vec![("VpcId", r(id))]),
            ));
            // ゲートウェイが VPC に付く前に経路を作ると、失敗する
            let route = part(
                &format!("{id}PublicRoute"),
                "AWS::EC2::Route",
                comment("外への経路", "route to the internet"),
                map(vec![
                    ("RouteTableId", r(&table)),
                    ("DestinationCidrBlock", s("0.0.0.0/0")),
                    ("GatewayId", r(&gateway)),
                ]),
            );
            out.add(route.after(vec![attach]));
        }
        added(cx, n, &lay, out);
    }
}

/// 図にないのに足したもの・変えたものを、1 件のお知らせにまとめる。
fn added(cx: &Ctx, n: &Node, lay: &network::Layout, out: &mut Out) {
    let title = cx.title(&n.id);
    let en = cx.en;
    let mut extras: Vec<&str> = Vec::new();
    if lay.slots.iter().any(|s| s.public) {
        extras.push(if en {
            "an internet gateway and a route out for the public subnets"
        } else {
            "インターネットゲートウェイとパブリックのサブネットから外への経路"
        });
    }
    if !lay.nats.is_empty() {
        let routed = lay.nats.iter().any(|(nat, _)| lay.uses(nat));
        extras.push(match (en, routed) {
            (true, true) => {
                "an Elastic IP for the NAT gateway and a route to it for the private subnets"
            }
            (true, false) => "an Elastic IP for the NAT gateway",
            (false, true) => "NAT ゲートウェイの Elastic IP とプライベートのサブネットからの経路",
            (false, false) => "NAT ゲートウェイの Elastic IP",
        });
    }
    // セキュリティグループを持つのは、サブネットに置かれて、コードに出る部品（NAT ゲートウェイは持たない）
    let guarded = network::inside(cx, n).into_iter().any(|c| {
        c.kind != "natgw" && c.kind != "subnet" && cx.emits(c) && network::place(cx, c).is_some()
    });
    if guarded {
        extras.push(if en {
            "a security group for each part inside (inbound only from parts connected by a line)"
        } else {
            "中の部品ごとのセキュリティグループ（内向きは線でつないだ相手だけ）"
        });
    }
    let mut text = String::new();
    if !extras.is_empty() {
        text += &if en {
            format!(
                "Added what \"{title}\" needs but the diagram does not show: {}.",
                extras.join("; ")
            )
        } else {
            format!(
                "「{title}」に、動かすのに要るが図にないものを足しました：{}。",
                extras.join("、")
            )
        };
    }
    if !lay.slots.is_empty() {
        let zones = network::ZONES;
        text += &if en {
            format!(
                " Availability Zones cannot be read from the diagram, so the subnets are spread over {zones} zones in the order they were placed."
            )
        } else {
            format!(
                "アベイラビリティゾーンは図からは決まらないので、サブネットを置いた順に {zones} つへ振り分けています。"
            )
        };
    }
    let mut ids = vec![n.id.clone()];
    if !lay.changes.is_empty() {
        let items: Vec<String> = lay
            .changes
            .iter()
            .map(|c| {
                let name = cx.title(&c.node);
                let why = match (&c.why, en) {
                    (Why::Tidied, true) => "rewritten to the start of the range".to_string(),
                    (Why::Tidied, false) => "範囲の先頭に直しました".to_string(),
                    (Why::Outside, true) => "it was outside the VPC range".to_string(),
                    (Why::Outside, false) => "VPC の範囲の外のため".to_string(),
                    (Why::Overlap(other), true) => {
                        format!("it overlapped \"{}\"", cx.title(other))
                    }
                    (Why::Overlap(other), false) => {
                        format!("「{}」と重なるため", cx.title(other))
                    }
                };
                if c.node != n.id {
                    ids.push(c.node.clone());
                }
                if en {
                    format!("\"{name}\" {} → {} ({why})", c.from, c.to)
                } else {
                    format!("「{name}」{} → {}（{why}）", c.from, c.to)
                }
            })
            .collect();
        text += &if en {
            format!(" Changed CIDRs: {}.", items.join(", "))
        } else {
            format!("CIDR を変えました：{}。", items.join("、"))
        };
    }
    if !text.is_empty() {
        out.notice("adjusted", text.trim().to_string(), ids);
    }
}
