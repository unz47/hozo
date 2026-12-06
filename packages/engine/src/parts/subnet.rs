//! サブネット（VPC の中の区画）。サブネットと、ルートテーブルへのひも付けを出す。
//!
//! ほかの部品は、`network::place` でサブネットの論理 ID を引く（`!Ref {id}` がサブネットの ID）。
//! ゾーンと CIDR の決め方は `network::layout` にある。
//! パブリックのサブネットは VPC のパブリックのルートテーブルを、プライベートのサブネットは、
//! 同じ VPC に NAT ゲートウェイがあれば、そのルートテーブルを使う（なければ VPC の既定のまま。外へは出ない）。

use super::{Part, natgw, vpc};
use crate::ir::{Group, Resource, map, r, s, zone};
use crate::model::Node;
use crate::network::{self, Lost};
use crate::wire::{Ctx, Out};

pub struct Def;

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Subnet")
    }

    /// VPC の中にあり、CIDR が決まるときだけ出る。
    fn emits(&self, cx: &Ctx, n: &Node) -> bool {
        cx.node(&n.id)
            .is_some_and(|n| network::place_of_subnet(cx, n).is_some())
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let Some(n) = cx.node(&n.id) else { return };
        let (id, title) = (cx.lid(&n.id), cx.title(&n.id));
        let Some(vpc) = network::vpc_box(cx, n) else {
            out.notice(
                "pending",
                if cx.en {
                    format!(
                        "\"{title}\" is not in the code, because a subnet is a section of a VPC. Place it in a VPC box."
                    )
                } else {
                    format!(
                        "「{title}」は、コードに出していません。サブネットは VPC の中の区画のためです。VPC の箱の中に置くと出ます。"
                    )
                },
                network::ids_inside(cx, n),
            );
            return;
        };
        let lay = network::layout(cx, vpc);
        let Some(range) = lay.range else {
            // VPC が出ない。理由は、VPC のお知らせに出ている
            return;
        };
        let Some(slot) = lay.slot(n) else {
            let lost = lay.lost.iter().find(|(l, _)| l.id == n.id);
            let text = match (lost.map(|(_, why)| why), cx.en) {
                (Some(Lost::NoRoom(len)), false) => format!(
                    "「{title}」は、コードに出していません。VPC の範囲（{range}）に、/{len} の空きがないためです。サブネットの CIDR を小さくするか、VPC の CIDR を広げてください。それまで、中の部品は VPC につながりません。"
                ),
                (Some(Lost::NoRoom(len)), true) => format!(
                    "\"{title}\" is not in the code, because the VPC range ({range}) has no room left for a /{len}. Make the subnet's CIDR smaller or the VPC's CIDR larger. Until then, the parts inside are not connected to a VPC."
                ),
                (Some(Lost::Unreadable(cidr)), false) => format!(
                    "「{title}」は、コードに出していません。CIDR「{cidr}」を使えないためです。10.0.1.0/24 のように、/16 から /28 の大きさで書いてください。それまで、中の部品は VPC につながりません。"
                ),
                (Some(Lost::Unreadable(cidr)), true) => format!(
                    "\"{title}\" is not in the code, because its CIDR \"{cidr}\" cannot be used. Write it like 10.0.1.0/24, with a size from /16 to /28. Until then, the parts inside are not connected to a VPC."
                ),
                (None, _) => return,
            };
            out.notice("pending", text, network::ids_inside(cx, n));
            return;
        };
        let vpc_id = cx.lid(&vpc.id);
        let props = map(vec![
            ("VpcId", r(vpc_id)),
            ("CidrBlock", s(&slot.cidr.to_string())),
            ("AvailabilityZone", zone(slot.zone)),
        ]);
        out.add(cx.part(n, "AWS::EC2::Subnet", props));

        let table = if slot.public {
            Some(vpc::public_table_id(vpc_id))
        } else {
            let nat = lay.nat_for(slot);
            nat.map(|nat| natgw::table_id(cx.lid(&nat.id)))
        };
        if let Some(table) = table {
            let comment = if cx.en {
                format!("{title}: which route table it uses")
            } else {
                format!("{title} が使うルートテーブル")
            };
            let props = map(vec![("SubnetId", r(id)), ("RouteTableId", r(&table))]);
            out.add(Resource::new(
                &format!("{id}RouteTableAssociation"),
                "AWS::EC2::SubnetRouteTableAssociation",
                Group::Part,
                &n.id,
                &comment,
                props,
            ));
        }
    }
}
