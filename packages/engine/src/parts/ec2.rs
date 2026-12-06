//! EC2（サーバー）。インスタンスと、そのロール・インスタンスプロファイルを出す。
//! サブネットの中でしか動かない。
//!
//! - OS は図からは決まらないので、最新の Amazon Linux 2023 を、AWS が公開している SSM パラメータから引く
//! - SSH の鍵と、22 番の内向きは作らない。入るときは Session Manager を使う
//! - 項目「台数」が 2 以上なら、同じ設定のインスタンスを台数ぶん出す（`{id}`、`{id}Instance2`、…）
//! - インスタンスは環境変数を持てないので、つないだ相手の場所は、インスタンスのタグにする
//! - ファイルシステム（EFS）は、最初の起動のときに、ユーザーデータのスクリプトでマウントする
//!
//! 自分に伝えること：`mount.efs`（マウントするファイルシステム。`efs.rs` から。値の欄は `efs::field` で引く。
//! `other` はファイルシステムの論理 ID。`depends_on` は、先に要るマウントターゲットとポリシー）。
//!
//! ほかの部品から参照できるもの：`instance_ids`（すべてのインスタンスの論理 ID）、`PORT`。

use super::{Part, efs};
use crate::ir::{Group, Resource, Val, att, list, map, owned, r, s, sub};
use crate::model::Node;
use crate::network;
use crate::wire::{Ctx, Out, document};

pub struct Def;

/// サーバーが待ち受けるポート（ロードバランサーが振り分ける先）。図からは決まらないので、HTTP の標準にしている。
pub const PORT: i64 = 80;

/// 1 つの部品から出すインスタンスの上限。これより多いときは、Auto Scaling グループを使うほうがよい。
const MAX_COUNT: i64 = 10;

const DEFAULT_CLASS: &str = "t4g.micro";

/// 項目「サイズ」（インスタンスタイプ）。
fn class(n: &Node) -> &str {
    let text = n.text("class").map(str::trim).unwrap_or("");
    if text.is_empty() { DEFAULT_CLASS } else { text }
}

/// インスタンスタイプが、Arm（Graviton）のものか。OS のイメージは、CPU の種類ごとに別になっている。
/// Graviton は、世代の数字のあとに `g` が付く（`t4g`・`m7gd`・`c7gn`）。`a1` も Arm。
fn arm(class: &str) -> bool {
    let family = class.split('.').next().unwrap_or("");
    let after = family.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let options = after.trim_start_matches(|c: char| c.is_ascii_digit());
    family == "a1" || options.contains('g')
}

fn count(n: &Node) -> i64 {
    n.number("count", 1, 1, MAX_COUNT)
}

/// 最初の起動のときに、ファイルシステム（EFS）をマウントするスクリプト（`!Sub` の中身）。なければ `None`。
/// TLS と IAM の認可を使い、アクセスポイントを通す（ファイルシステムのポリシーが、それ以外を断る）。
/// `/etc/fstab` に書くので、再起動のあとも付きなおす。
fn mount_script(cx: &Ctx, n: &Node) -> Option<String> {
    let mut lines = Vec::new();
    for f in cx.facts(n, "mount.efs") {
        let Some(Val::Str(path)) = efs::field(&f.value, "Path") else {
            continue;
        };
        let mode = match efs::field(&f.value, "ReadOnly") {
            Some(Val::Bool(true)) => "ro,",
            _ => "",
        };
        let (system, point) = (&f.other, efs::access_point_id(&f.other));
        lines.push(format!("mkdir -p {path}"));
        lines.push(format!(
            "echo '${{{system}}}:/ {path} efs _netdev,noresvport,{mode}tls,iam,accesspoint=${{{point}}} 0 0' >> /etc/fstab"
        ));
    }
    if lines.is_empty() {
        return None;
    }
    // マウントの道具（amazon-efs-utils）は、Amazon Linux 2023 に初めからは入っていない
    let head = ["#!/bin/bash", "dnf install -y amazon-efs-utils"];
    let all = head.into_iter().map(String::from).chain(lines);
    let mut text: Vec<String> = all.collect();
    text.push("mount -a -t efs".to_string());
    Some(text.join("\n") + "\n")
}

/// この部品が出すインスタンスの論理 ID（1 台めが `{id}`）。ロードバランサーが、振り分け先にする。
pub fn instance_ids(cx: &Ctx, n: &Node) -> Vec<String> {
    let id = cx.lid(&n.id);
    let rest = (2..=count(n)).map(|i| format!("{id}Instance{i}"));
    std::iter::once(id.to_string()).chain(rest).collect()
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Instance")
    }

    fn emits(&self, cx: &Ctx, n: &Node) -> bool {
        network::place(cx, n).is_some()
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let Some(here) = network::place(cx, n) else {
            return network::notice_unplaced(cx, n, out);
        };
        let id = cx.lid(&n.id);
        let title = cx.title(&n.id);
        let role = cx.role_of(n);
        let profile = format!("{id}InstanceProfile");
        let image = format!("{id}Image");
        let group = att(&network::security_group_id(cx, n), "GroupId");

        let class = class(n);
        let cpu = if arm(class) { "arm64" } else { "x86_64" };
        // 値は SSM のパラメータの名前。スタックを作る・更新するときに、CloudFormation がイメージの ID に引きなおす
        out.param(
            &image,
            map(vec![
                ("Type", s("AWS::SSM::Parameter::Value<AWS::EC2::Image::Id>")),
                (
                    "Default",
                    s(&format!(
                        "/aws/service/ami-amazon-linux-latest/al2023-ami-kernel-default-{cpu}"
                    )),
                ),
            ]),
        );
        out.notice(
            "adjusted",
            if cx.en {
                format!(
                    "\"{title}\" runs the latest Amazon Linux 2023 ({cpu}), because the diagram does not say which OS to run. Change it through the parameter ({image}). When a newer image is out at the time the stack is updated, the server is replaced."
                )
            } else {
                format!(
                    "「{title}」の OS は、最新の Amazon Linux 2023（{cpu}）にしました。どの OS を動かすかは、図からは決まらないためです。パラメータ（{image}）で変えられます。スタックを更新するときに新しいイメージが出ていると、サーバーは作り直されます。"
                )
            },
            vec![n.id.clone()],
        );
        out.notice(
            "adjusted",
            if cx.en {
                format!(
                    "\"{title}\" has no SSH key and no inbound rule for port 22, so that it is not reachable from outside. To log in, use Session Manager: the policy it needs (AmazonSSMManagedInstanceCore) was added to the role."
                )
            } else {
                format!(
                    "「{title}」には、SSH の鍵と 22 番ポートの入口を作っていません。外から届かないようにするためです。中に入るときは Session Manager を使えるように、ロールに必要な権限（AmazonSSMManagedInstanceCore）を付けました。"
                )
            },
            vec![n.id.clone()],
        );
        if here.public {
            out.notice(
                "adjusted",
                if cx.en {
                    format!(
                        "\"{title}\" gets a public IP address. In a public subnet, it cannot go out to the internet without one. Nothing can connect in from outside: the security group has no inbound rule for that."
                    )
                } else {
                    format!(
                        "「{title}」に、公開の IP アドレスを付けました。パブリックのサブネットでは、これがないと外へ出られないためです。外から入ってくる通信は、セキュリティグループで閉じたままです。"
                    )
                },
                vec![n.id.clone()],
            );
        }
        let ids = instance_ids(cx, n);
        if ids.len() > 1 {
            let asked = n.number("count", 1, 1, i64::MAX);
            let made = ids.len();
            out.notice(
                "adjusted",
                match (cx.en, asked > MAX_COUNT) {
                    (true, false) => format!(
                        "\"{title}\" became {made} servers with the same settings, in the same subnet. To change the number automatically, or to spread them over Availability Zones, use an Auto Scaling group instead."
                    ),
                    (false, false) => format!(
                        "「{title}」は、同じ設定のサーバー {made} 台にしました（同じサブネットに並びます）。台数を自動で増減させたり、アベイラビリティゾーンに分けたりするには、Auto Scaling グループに書きかえてください。"
                    ),
                    (true, true) => format!(
                        "\"{title}\" became {made} servers with the same settings, not {asked}. One part makes up to {MAX_COUNT}, because each server is written out one by one. For more, use an Auto Scaling group instead."
                    ),
                    (false, true) => format!(
                        "「{title}」は、{asked} 台ではなく、同じ設定のサーバー {made} 台にしました。1 台ずつ書き出すので、1 つの部品から出すのは {MAX_COUNT} 台までにしているためです。それより多いときは、Auto Scaling グループに書きかえてください。"
                    ),
                },
                vec![n.id.clone()],
            );
        }

        // つないだ相手の場所。インスタンスには環境変数の入れ物がないので、タグにして、メタデータから読めるようにする
        let mut lines = Vec::new();
        let mut names = Vec::new();
        let tags: Vec<Val> = cx
            .envs(n)
            .into_iter()
            .map(|(name, value)| {
                let (edge, value) = match value {
                    Val::Owned(edge, inner) => (Some(edge), *inner),
                    other => (None, other),
                };
                let item = map(vec![("Key", s(&name)), ("Value", value)]);
                names.push(name);
                match edge {
                    Some(edge) => {
                        lines.push(edge.clone());
                        owned(&edge, item)
                    }
                    None => item,
                }
            })
            .collect();
        if !tags.is_empty() {
            let names = names.join(if cx.en { ", " } else { "、" });
            out.notice(
                "adjusted",
                if cx.en {
                    format!(
                        "Where the connected parts are ({names}) is given to \"{title}\" as instance tags, because a server has no place for environment variables. Read them inside the server from the instance metadata (latest/meta-data/tags/instance/)."
                    )
                } else {
                    format!(
                        "「{title}」には、つないだ相手の場所（{names}）を、インスタンスのタグで渡しています。サーバーには環境変数の入れ物がないためです。サーバーの中からは、インスタンスメタデータ（latest/meta-data/tags/instance/）で読めます。"
                    )
                },
                [vec![n.id.clone()], lines].concat(),
            );
        }

        // ファイルシステム（EFS）。マウントターゲットと権限ができてから起動する
        let script = mount_script(cx, n);
        let mut waits: Vec<String> = Vec::new();
        if script.is_some() {
            let mounted = cx.facts(n, "mount.efs");
            for id in mounted.iter().flat_map(|f| &f.depends_on) {
                if !waits.contains(id) {
                    waits.push(id.clone());
                }
            }
            let quote = |node: &str| {
                let name = cx.title(node);
                if cx.en {
                    format!("\"{name}\"")
                } else {
                    format!("「{name}」")
                }
            };
            let names: Vec<String> = mounted.iter().map(|f| quote(&f.other_node)).collect();
            let lines = mounted.iter().map(|f| f.edge.clone());
            let ids: Vec<String> = std::iter::once(n.id.clone()).chain(lines).collect();
            out.notice(
                "adjusted",
                if cx.en {
                    format!(
                        "\"{title}\" mounts {} under /mnt/ with a script that runs at its first boot (user data), because a server has no setting for file systems. The script assumes Amazon Linux 2023 and installs amazon-efs-utils. It runs only once: after adding or changing a line on a server that already exists, replace the server or mount by hand.",
                        names.join(", ")
                    )
                } else {
                    format!(
                        "「{title}」は、最初の起動のときに走るスクリプト（ユーザーデータ）で、{}を /mnt/ の下にマウントします。サーバーには、ファイルシステムをつなぐ設定の欄がないためです。スクリプトは Amazon Linux 2023 が前提で、amazon-efs-utils を入れます。走るのは 1 回だけなので、すでにあるサーバーに線を足したり変えたりしたときは、サーバーを作り直すか、手でマウントしてください。",
                        names.join("")
                    )
                },
                ids.clone(),
            );
            if !here.public && here.nat.is_none() {
                out.notice(
                    "pending",
                    if cx.en {
                        format!(
                            "\"{title}\" cannot mount {} yet. The script downloads amazon-efs-utils, which is reached by going out of the VPC, and \"{title}\" is in a private subnet of a VPC with no NAT gateway. Place a NAT gateway in a public subnet, or use an image that already has amazon-efs-utils.",
                            names.join(", ")
                        )
                    } else {
                        format!(
                            "「{title}」は、まだ{}をマウントできません。スクリプトが入れる amazon-efs-utils は VPC の外から取ってきますが、「{title}」はプライベートのサブネットにあり、VPC に NAT ゲートウェイがないためです。パブリックのサブネットに NAT ゲートウェイを置くか、amazon-efs-utils が入ったイメージを使ってください。",
                            names.join("")
                        )
                    },
                    ids,
                );
            }
        }

        for (i, instance) in ids.iter().enumerate() {
            let mut p = vec![
                ("InstanceType", s(class)),
                ("ImageId", r(&image)),
                ("IamInstanceProfile", r(&profile)),
            ];
            // メタデータは、トークンを使う読み方（IMDSv2）だけにする
            let mut metadata = vec![("HttpTokens", s("required"))];
            if !tags.is_empty() {
                metadata.push(("InstanceMetadataTags", s("enabled")));
            }
            p.push(("MetadataOptions", map(metadata)));
            if here.public {
                // 公開の IP アドレスを付けるときは、サブネットとグループを、ネットワークの口の側に書く決まり
                let nic = map(vec![
                    ("DeviceIndex", s("0")),
                    ("SubnetId", r(&here.subnet_id)),
                    ("GroupSet", list(vec![group.clone()])),
                    ("AssociatePublicIpAddress", Val::Bool(true)),
                ]);
                p.push(("NetworkInterfaces", list(vec![nic])));
            } else {
                p.push(("SubnetId", r(&here.subnet_id)));
                p.push(("SecurityGroupIds", list(vec![group.clone()])));
            }
            if !tags.is_empty() {
                p.push(("Tags", list(tags.clone())));
            }
            if let Some(script) = &script {
                p.push(("UserData", map(vec![("Fn::Base64", sub(script))])));
            }
            let mut res = if i == 0 {
                cx.part(n, "AWS::EC2::Instance", map(p))
            } else {
                let comment = if cx.en {
                    format!("{title} (server {})", i + 1)
                } else {
                    format!("{title}（{} 台め）", i + 1)
                };
                let typ = "AWS::EC2::Instance";
                Resource::new(instance, typ, Group::Part, &n.id, &comment, map(p))
            };
            if here.public {
                // 公開の IP アドレスは、インターネットゲートウェイが VPC に付いてからでないと使えない
                res = res.after(vec![format!("{}GatewayAttachment", here.vpc_id)]);
            }
            out.add(res.after(waits.clone()));
        }

        let comment = |ja: &str, en: &str| {
            if cx.en {
                format!("{en} {title}")
            } else {
                format!("{title} {ja}")
            }
        };
        // ロール：サーバーの中のプログラムが、ほかのリソースを使うときの権限。線のポリシーはここに付く
        let props = map(vec![
            (
                "AssumeRolePolicyDocument",
                document(vec![map(vec![
                    ("Effect", s("Allow")),
                    ("Principal", map(vec![("Service", s("ec2.amazonaws.com"))])),
                    ("Action", s("sts:AssumeRole")),
                ])]),
            ),
            (
                "ManagedPolicyArns",
                list(vec![sub(
                    "arn:${AWS::Partition}:iam::aws:policy/AmazonSSMManagedInstanceCore",
                )]),
            ),
        ]);
        out.add(Resource::new(
            &role,
            "AWS::IAM::Role",
            Group::Permission,
            &n.id,
            &comment("のロール", "Role for"),
            props,
        ));
        // インスタンスにロールを持たせるには、プロファイルにくるむ
        out.add(Resource::new(
            &profile,
            "AWS::IAM::InstanceProfile",
            Group::Permission,
            &n.id,
            &comment(
                "にロールを持たせるプロファイル",
                "Instance profile that gives the role to",
            ),
            map(vec![("Roles", list(vec![r(&role)]))]),
        ));
        network::security_group(cx, n, out);
        // 公開の IP アドレスを持てるので、パブリックのサブネットなら外へ出られる
        network::notice_no_way_out(cx, n, out, true);
    }
}

#[cfg(test)]
mod tests {
    use super::arm;

    #[test]
    fn インスタンスタイプから_cpu_の種類を見分ける() {
        for class in [
            "t4g.micro",
            "m7gd.large",
            "c7gn.xlarge",
            "a1.medium",
            "g5g.xlarge",
            "r8g.large",
        ] {
            assert!(arm(class), "{class}");
        }
        for class in [
            "t3.micro",
            "m5.large",
            "g4dn.xlarge",
            "g5.xlarge",
            "c6i.large",
            "m7a.large",
            "",
        ] {
            assert!(!arm(class), "{class}");
        }
    }
}
