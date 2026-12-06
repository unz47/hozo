//! EFS（ファイル）。サブネットの箱に置かれるまでは、コードに出ない。
//!
//! - ファイルシステム（`{id}`）。TLS を使わない接続は、ファイルシステムのポリシーで断る。
//!   ポリシーがあるあいだは、IAM で許されたロールしかマウントできない（線が、相手のロールにポリシーを足す）
//! - マウントターゲット（`{id}MountTarget{サブネット}`）。VPC のゾーンごとに 1 つ。
//!   部品は、自分と同じゾーンのマウントターゲットを通ってつなぐ
//! - アクセスポイント（`{id}AccessPoint`）。関数は、アクセスポイントを通してしかマウントできない
//! - セキュリティグループ（`{id}SecurityGroup`。NFS の 2049 を、線が 1 本ずつあける）
//!
//! 相手（処理の部品）に伝えること：
//! - `mount.efs`（マウントするファイルシステム。値は `FileSystemId`・`AccessPointId`・`AccessPointArn`・`Path`・
//!   `ReadOnly` の組で、`field` で引く。`other` はファイルシステムの論理 ID。`depends_on` は、先に要るマウントターゲットとポリシー）。
//!   マウントは、TLS と IAM の認可を使うこと（使わないと、ファイルシステムのポリシーが断る）。
//!   読むのは `lambda.rs`（1 つだけ）、`ecs.rs`（タスク定義のボリューム）、`ec2.rs`（起動時のマウント）

use super::Part;
use crate::ir::{Group, Resource, Val, att, list, map, r, s};
use crate::model::Node;
use crate::network;
use crate::wire::{Ctx, Out, Wire, document};

pub struct Def;

/// マウントターゲットが受けつけるポート（NFS）。
pub const PORT: i64 = 2049;

/// アクセスポイントが使う利用者とグループの番号。root（0）にはしない。
const USER: &str = "1000";

/// アクセスポイントの論理 ID。
pub fn access_point_id(lid: &str) -> String {
    format!("{lid}AccessPoint")
}

/// `mount.efs` の値から、欄を引く（`FileSystemId`・`AccessPointId`・`AccessPointArn`・`Path`・`ReadOnly`）。
pub fn field<'a>(value: &'a Val, key: &str) -> Option<&'a Val> {
    let Val::Map(entries) = value else {
        return None;
    };
    entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// マウントターゲットを置くサブネット（部品）。VPC のゾーンごとに 1 つで、先頭は `n` のサブネット。
/// ほかのゾーンは、同じ種類（パブリック／プライベート）のサブネットを優先する。
/// マウントターゲットは 1 つのゾーンに 1 つしか作れず、部品は同じゾーンのものを通ってつなぐ。
fn mounts<'a>(cx: &Ctx<'a>, n: &Node) -> Vec<&'a Node> {
    let Some(here) = network::place(cx, n) else {
        return Vec::new();
    };
    let lay = network::layout(cx, here.vpc);
    let mut found = vec![(here.zone, here.subnet)];
    for same in [true, false] {
        for slot in &lay.slots {
            let taken = found.iter().any(|(zone, _)| *zone == slot.zone);
            if !taken && (slot.public == here.public) == same {
                found.push((slot.zone, slot.node));
            }
        }
    }
    found.into_iter().map(|(_, subnet)| subnet).collect()
}

/// `from` と `to` が、同じ VPC のサブネットに置かれているか。
fn reaches(cx: &Ctx, from: &Node, to: &Node) -> bool {
    let (Some(a), Some(z)) = (network::place(cx, from), network::place(cx, to)) else {
        return false;
    };
    a.vpc.id == z.vpc.id
}

fn mount_target_id(cx: &Ctx, lid: &str, subnet: &Node) -> String {
    format!("{lid}MountTarget{}", cx.lid(&subnet.id))
}

/// 関数がマウントできるファイルシステムは 1 つだけ。最初につないだ、届くものを使う。
fn first_for<'a>(cx: &Ctx<'a>, from: &Node) -> Option<&'a Node> {
    let lines = cx.lines_from(from).into_iter();
    let mut targets = lines.filter_map(|e| cx.node(&e.target));
    // 届かないもの（別の VPC にある）は数えない
    targets.find(|t| t.kind == "efs" && reaches(cx, from, t))
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("FileSystem")
    }

    fn emits(&self, cx: &Ctx, n: &Node) -> bool {
        network::place(cx, n).is_some()
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        if network::place(cx, n).is_none() {
            return network::notice_unplaced(cx, n, out);
        }
        let Some(group) = network::security_group(cx, n, out) else {
            return;
        };
        let (id, title) = (cx.lid(&n.id), cx.title(&n.id));
        // TLS を使わない接続を断る。自分の ARN は自分の中に書けないので、`Resource` は省く（このファイルシステムを指す）
        let policy = document(vec![map(vec![
            ("Effect", s("Deny")),
            ("Principal", map(vec![("AWS", s("*"))])),
            ("Action", s("*")),
            (
                "Condition",
                map(vec![(
                    "Bool",
                    map(vec![("aws:SecureTransport", s("false"))]),
                )]),
            ),
        ])]);
        let props = map(vec![
            ("Encrypted", Val::Bool(n.flag("encrypted", true))),
            ("FileSystemPolicy", policy),
        ]);
        // 消してもデータを残す（2026-12-05 の判断。docs/decisions.md）
        out.add(
            cx.part(n, "AWS::EFS::FileSystem", props)
                .keep(Some("Retain"), Some("Retain")),
        );

        let subnets = mounts(cx, n);
        for subnet in &subnets {
            let name = cx.title(&subnet.id);
            let comment = if cx.en {
                format!("Mount target for {title} in {name}")
            } else {
                format!("{title} のマウントターゲット（{name}）")
            };
            let props = map(vec![
                ("FileSystemId", r(id)),
                ("SubnetId", r(cx.lid(&subnet.id))),
                ("SecurityGroups", list(vec![group.clone()])),
            ]);
            out.add(Resource::new(
                &mount_target_id(cx, id, subnet),
                "AWS::EFS::MountTarget",
                Group::Part,
                &n.id,
                &comment,
                props,
            ));
        }

        let comment = if cx.en {
            format!("Access point for {title}")
        } else {
            format!("{title} のアクセスポイント")
        };
        // 決まった利用者として、決まったフォルダだけを見せる。フォルダは、なければ作られる
        let props = map(vec![
            ("FileSystemId", r(id)),
            ("PosixUser", map(vec![("Uid", s(USER)), ("Gid", s(USER))])),
            (
                "RootDirectory",
                map(vec![
                    ("Path", s("/data")),
                    (
                        "CreationInfo",
                        map(vec![
                            ("OwnerUid", s(USER)),
                            ("OwnerGid", s(USER)),
                            ("Permissions", s("750")),
                        ]),
                    ),
                ]),
            ),
        ]);
        out.add(Resource::new(
            &access_point_id(id),
            "AWS::EFS::AccessPoint",
            Group::Part,
            &n.id,
            &comment,
            props,
        ));

        if subnets.len() > 1 {
            let quote = |s: &&Node| {
                let name = cx.title(&s.id);
                if cx.en {
                    format!("\"{name}\"")
                } else {
                    format!("「{name}」")
                }
            };
            let names: Vec<String> = subnets[1..].iter().map(quote).collect();
            out.notice(
                "adjusted",
                if cx.en {
                    format!(
                        "Added a mount target for \"{title}\" in {} as well. A part connects through the mount target in its own Availability Zone, so each zone of the VPC has one.",
                        names.join(", ")
                    )
                } else {
                    format!(
                        "「{title}」のマウントターゲットを、{}にも足しました。部品は、自分と同じアベイラビリティゾーンのマウントターゲットを通ってつなぐので、VPC のゾーンごとに 1 つ置いています。",
                        names.join("")
                    )
                },
                vec![n.id.clone()],
            );
        }
    }

    /// 処理の部品 → ファイルシステム：2049 の穴、マウントする権限、マウントの設定。
    fn incoming(&self, cx: &Ctx, w: &Wire, out: &mut Out) {
        let (a, z) = (cx.title(&w.src.id), cx.title(&w.dst.id));
        // 関数がマウントできるのは 1 つだけ（AWS 側の制約）
        // 届かない線は、下で理由を知らせる
        let single = w.src.kind == "lambda" && reaches(cx, w.src, w.dst);
        let first = first_for(cx, w.src).filter(|_| single);
        if let Some(used) = first.filter(|f| f.id != w.dst.id) {
            let used = cx.title(&used.id);
            out.notice(
                "pending",
                if cx.en {
                    format!(
                        "The line from \"{a}\" to \"{z}\" is not in the code. A function can mount only one file system, and \"{used}\" is used."
                    )
                } else {
                    format!(
                        "「{a}」から「{z}」への線は、コードに出していません。関数がマウントできるファイルシステムは 1 つだけのためです。「{used}」をマウントしています。"
                    )
                },
                vec![w.edge.id.clone()],
            );
            return;
        }
        if let Err(why) = network::open(cx, w, out, PORT) {
            return network::notice_blocked(cx, w, out, why);
        }
        let id = &w.z;
        let point = access_point_id(id);
        // 書くだけの線でも、マウントの権限は要る
        let mut actions = vec![s("elasticfilesystem:ClientMount")];
        if w.write {
            actions.push(s("elasticfilesystem:ClientWrite"));
        }
        let st = map(vec![
            ("Effect", s("Allow")),
            ("Action", list(actions)),
            ("Resource", att(id, "Arn")),
            // アクセスポイントを通したときだけ（ファイルシステムの根もとは見せない）
            (
                "Condition",
                map(vec![(
                    "StringEquals",
                    map(vec![(
                        "elasticfilesystem:AccessPointArn",
                        att(&point, "Arn"),
                    )]),
                )]),
            ),
        ]);
        let policy_id = w.policy(out, w.src, w.verbs(), vec![st]);

        // 関数のマウント先は `/mnt/` の下でなければならない。ほかの部品も、同じ場所にそろえる
        let path = format!("/mnt/{}", id.to_lowercase());
        let value = map(vec![
            ("FileSystemId", r(id)),
            ("AccessPointId", r(&point)),
            ("AccessPointArn", att(&point, "Arn")),
            ("Path", s(&path)),
            // 読むだけの線には、書く権限（ClientWrite）を付けていない
            ("ReadOnly", Val::Bool(!w.write)),
        ]);
        // マウントターゲットができる前にマウントすると失敗するので、相手はそれを待つ
        let mut depends_on: Vec<String> = mounts(cx, w.dst)
            .iter()
            .map(|subnet| mount_target_id(cx, id, subnet))
            .collect();
        depends_on.push(policy_id);
        w.tell(out, w.src, "mount.efs", value, depends_on);
        w.env(out, "EFS_MOUNT_PATH", s(&path));
    }
}
