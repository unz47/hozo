//! NAT ゲートウェイ（プライベートのサブネットから外への出口）。
//! NAT ゲートウェイと Elastic IP、出口にするサブネットがあれば、そのルートテーブルと既定の経路を出す。
//!
//! パブリックのサブネットに置かれたときだけ出る（プライベートのサブネットからは、外へ出られない）。
//! どのサブネットがどの NAT ゲートウェイを使うかは `network::layout` が決める。
//! 線は natgw → external だけで、コードには出ない。

use super::{Part, vpc};
use crate::ir::{Group, Resource, att, map, r, s};
use crate::model::Node;
use crate::network;
use crate::wire::{Ctx, Out};

pub struct Def;

/// この NAT ゲートウェイを出口にするサブネットが使う、ルートテーブルの論理 ID。
pub(crate) fn table_id(nat: &str) -> String {
    format!("{nat}RouteTable")
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Nat")
    }

    fn emits(&self, cx: &Ctx, n: &Node) -> bool {
        network::place(cx, n).is_some_and(|p| p.public)
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let (id, title) = (cx.lid(&n.id), cx.title(&n.id));
        let Some(here) = network::place(cx, n) else {
            // サブネットがコードに出ないときは、サブネットの側のお知らせに入っている
            if network::subnet_box(cx, n).is_none() {
                out.notice(
                    "pending",
                    if cx.en {
                        format!(
                            "\"{title}\" is not in the code, because a NAT gateway works inside a VPC. Place it in a public subnet box."
                        )
                    } else {
                        format!(
                            "「{title}」は、コードに出していません。NAT ゲートウェイは VPC の中で動くためです。パブリックのサブネットの箱に置くと出ます。"
                        )
                    },
                    vec![n.id.clone()],
                );
            }
            return;
        };
        if !here.public {
            let subnet = cx.title(&here.subnet.id);
            out.notice(
                "pending",
                if cx.en {
                    format!(
                        "\"{title}\" is not in the code. It is in the private subnet \"{subnet}\", and a NAT gateway there has no way out to the internet. Move it to a public subnet."
                    )
                } else {
                    format!(
                        "「{title}」は、コードに出していません。プライベートのサブネット「{subnet}」にあり、そこからは NAT ゲートウェイ自身が外へ出られないためです。パブリックのサブネットに移してください。"
                    )
                },
                vec![n.id.clone()],
            );
            return;
        }
        let eip = format!("{id}Eip");
        let comment = |ja: &str, en: &str| {
            if cx.en {
                format!("{title}: {en}")
            } else {
                format!("{title} の{ja}")
            }
        };
        let props = map(vec![
            ("AllocationId", att(&eip, "AllocationId")),
            ("SubnetId", r(&here.subnet_id)),
        ]);
        out.add(cx.part(n, "AWS::EC2::NatGateway", props));
        // VPC にインターネットゲートウェイが付く前に割り当てると、失敗する
        let res = Resource::new(
            &eip,
            "AWS::EC2::EIP",
            Group::Part,
            &n.id,
            &comment("固定の IP アドレス", "fixed IP address"),
            map(vec![("Domain", s("vpc"))]),
        );
        out.add(res.after(vec![vpc::attachment_id(&here.vpc_id)]));

        if !network::layout(cx, here.vpc).uses(n) {
            return;
        }
        let table = table_id(id);
        out.add(Resource::new(
            &table,
            "AWS::EC2::RouteTable",
            Group::Part,
            &n.id,
            &comment(
                "プライベートのサブネットのルートテーブル",
                "route table for private subnets",
            ),
            map(vec![("VpcId", r(&here.vpc_id))]),
        ));
        out.add(Resource::new(
            &format!("{id}Route"),
            "AWS::EC2::Route",
            Group::Part,
            &n.id,
            &comment("外への経路", "route to the internet"),
            map(vec![
                ("RouteTableId", r(&table)),
                ("DestinationCidrBlock", s("0.0.0.0/0")),
                ("NatGatewayId", r(id)),
            ]),
        ));
    }
}
