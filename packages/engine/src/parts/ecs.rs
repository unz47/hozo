//! ECS（コンテナ）。Fargate のサービスと、クラスター・タスク定義・ログの出力先・2 つのロールを出す。
//! サブネットの中でしか動かない（Fargate のタスクは、サブネットにネットワークの口を作る）。
//!
//! 自分に伝えること：
//! - `balancer`（リクエストを振り分けてくるロードバランサー。`alb.rs` から。
//!   値はターゲットグループ（`!Ref`）、`depends_on` はそのターゲットグループを使うリスナーかルール）
//! - `mount.efs`（マウントするファイルシステム。`efs.rs` から。値の欄は `efs::field` で引く。
//!   `depends_on` は、先に要るマウントターゲットとポリシー）
//!
//! ほかの部品から参照できるもの：`!Ref {id}`（サービスの ARN）、`cluster_id`・`task_definition_id`・
//! `execution_role_id` の論理 ID、`awsvpc`（タスクのネットワークの設定）、`PORT`・`CONTAINER`。

use super::{Part, efs};
use crate::ir::{Group, Resource, Val, att, list, map, owned, r, s};
use crate::model::Node;
use crate::network;
use crate::wire::{Ctx, Out, document};

pub struct Def;

/// コンテナが待ち受けるポート。図からは決まらないので、App Runner と同じにしている。
pub const PORT: i64 = 8080;
/// タスク定義の中の、コンテナの名前。
pub const CONTAINER: &str = "app";

/// Fargate が受けつける CPU（単位は 1/1024 vCPU）と、その CPU で選べるメモリ（MB）の下限・上限。
/// メモリは 1024 MB きざみ（0.25 vCPU だけは 512 MB から）。これ以外の組み合わせは、タスク定義の登録に失敗する。
const SIZES: [(&str, i64, i64, i64); 4] = [
    ("0.25 vCPU", 256, 512, 2048),
    ("0.5 vCPU", 512, 1024, 4096),
    ("1 vCPU", 1024, 2048, 8192),
    ("2 vCPU", 2048, 4096, 16384),
];

/// 1 つのサービスに登録できるターゲットグループの数（AWS 側の上限）。
const MAX_BALANCERS: usize = 5;

/// 1 つのサービスで動かせるタスクの数の、初期の上限。
const MAX_COUNT: i64 = 5000;

pub fn cluster_id(lid: &str) -> String {
    format!("{lid}Cluster")
}
pub fn task_definition_id(lid: &str) -> String {
    format!("{lid}TaskDefinition")
}
/// 実行ロール：ECS が、イメージを取り出してログを書くときの権限。
pub fn execution_role_id(lid: &str) -> String {
    format!("{lid}ExecutionRole")
}

/// タスクのネットワークの設定（`AwsvpcConfiguration` の中身）。サブネットに置かれていなければ `None`。
/// サービスと、タスクをじかに起動する部品（Step Functions）が、同じものを使う。
pub fn awsvpc(cx: &Ctx, n: &Node) -> Option<Val> {
    let here = network::place(cx, n)?;
    // パブリックのサブネットには NAT ゲートウェイへの経路がないので、公開の IP アドレスがないと外へ出られない
    let public_ip = if here.public { "ENABLED" } else { "DISABLED" };
    Some(map(vec![
        // 置かれたサブネットだけで動かす（ほかのサブネットへ、勝手に広げない）
        ("Subnets", list(vec![r(&here.subnet_id)])),
        (
            "SecurityGroups",
            list(vec![att(&network::security_group_id(cx, n), "GroupId")]),
        ),
        ("AssignPublicIp", s(public_ip)),
    ]))
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("EcsService")
    }

    fn emits(&self, cx: &Ctx, n: &Node) -> bool {
        network::place(cx, n).is_some()
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let Some(here) = network::place(cx, n) else {
            return network::notice_unplaced(cx, n, out);
        };
        let Some(awsvpc) = awsvpc(cx, n) else { return };
        let id = cx.lid(&n.id);
        let title = cx.title(&n.id);
        let role = cx.role_of(n);
        let execution_role = execution_role_id(id);
        let (cluster, task) = (cluster_id(id), task_definition_id(id));
        let (logs, image) = (format!("{id}LogGroup"), format!("{id}Image"));

        // イメージは図からは決まらない
        out.param(
            &image,
            map(vec![
                ("Type", s("String")),
                (
                    "Description",
                    s(
                        "Container image, e.g. 123456789012.dkr.ecr.ap-northeast-1.amazonaws.com/app:latest",
                    ),
                ),
            ]),
        );
        out.notice(
            "adjusted",
            if cx.en {
                format!(
                    "The container image for \"{title}\" is taken through a parameter ({image}), because the diagram does not say which image to run. It runs on Fargate and is expected to listen on port {PORT}. A cluster ({cluster}) and a log group ({logs}) were added, which a service needs."
                )
            } else {
                format!(
                    "「{title}」のコンテナイメージは、パラメータ（{image}）で受け取る形にしました。どのイメージを動かすかは、図からは決まらないためです。Fargate で動かし、コンテナは {PORT} 番ポートで待ち受ける前提です。サービスに要るクラスター（{cluster}）と、ログの出力先（{logs}）を足しました。"
                )
            },
            vec![n.id.clone()],
        );
        if here.public {
            out.notice(
                "adjusted",
                if cx.en {
                    format!(
                        "The tasks of \"{title}\" get public IP addresses. In a public subnet, a task cannot pull its image without one. Nothing can connect in from outside: the security group has no inbound rule for that."
                    )
                } else {
                    format!(
                        "「{title}」のタスクに、公開の IP アドレスを付けました。パブリックのサブネットでは、これがないとイメージを取り出せないためです。外から入ってくる通信は、セキュリティグループで閉じたままです。"
                    )
                },
                vec![n.id.clone()],
            );
        } else if here.nat.is_none() {
            // イメージの取り出しとログの送信は、VPC の外にある AWS の入口へ出ていく
            out.notice(
                "pending",
                if cx.en {
                    format!(
                        "\"{title}\" cannot start as it is. Pulling the image and sending logs go out of the VPC, and \"{title}\" is in a private subnet of a VPC with no NAT gateway. Place a NAT gateway in a public subnet, or set up VPC endpoints."
                    )
                } else {
                    format!(
                        "「{title}」は、このままでは起動できません。イメージの取り出しとログの送信は VPC の外へ出ますが、「{title}」はプライベートのサブネットにあり、VPC に NAT ゲートウェイがないためです。パブリックのサブネットに NAT ゲートウェイを置くか、VPC エンドポイントを用意してください。"
                    )
                },
                vec![n.id.clone()],
            );
        }

        let (cpu, memory) = size(cx, n, title, out);
        let count = n.number("count", 1, 0, MAX_COUNT);

        // ロードバランサー：ターゲットグループが、リスナーにつながってからでないと、サービスを作れない
        let mut depends_on = Vec::new();
        let facts = cx.facts(n, "balancer");
        let balancers: Vec<Val> = facts
            .iter()
            .take(MAX_BALANCERS)
            .map(|f| {
                depends_on.extend(f.depends_on.iter().cloned());
                let item = map(vec![
                    ("ContainerName", s(CONTAINER)),
                    ("ContainerPort", Val::Num(PORT)),
                    ("TargetGroupArn", f.value.clone()),
                ]);
                owned(&f.edge, item)
            })
            .collect();
        for f in facts.iter().skip(MAX_BALANCERS) {
            let from = cx.title(&f.other_node);
            out.notice(
                "pending",
                if cx.en {
                    format!(
                        "\"{title}\" is not registered with \"{from}\". A service can be registered with up to {MAX_BALANCERS} target groups, and the first {MAX_BALANCERS} lines are used. The target group for this line is in the code, but nothing answers behind it."
                    )
                } else {
                    format!(
                        "「{title}」は、「{from}」の振り分け先に登録していません。1 つのサービスを登録できるターゲットグループは {MAX_BALANCERS} つまでのためです。先につないだ {MAX_BALANCERS} 本を使っています。この線のターゲットグループはコードに出ていますが、振り分け先は空のままです。"
                    )
                },
                vec![f.edge.clone()],
            );
        }
        // ファイルシステム（EFS）：タスク定義のボリュームにして、コンテナにマウントする。
        // マウントターゲットができる前にタスクを起動すると失敗するので、サービスはそれを待つ
        let (mut volumes, mut mounts) = (Vec::new(), Vec::new());
        for f in cx.facts(n, "mount.efs") {
            let field = |key| efs::field(&f.value, key).cloned();
            let (Some(system), Some(point), Some(path)) =
                (field("FileSystemId"), field("AccessPointId"), field("Path"))
            else {
                continue;
            };
            // ボリュームの名前は、タスク定義の中で重ならないこと。ファイルシステムの論理 ID から作る
            let name = f.other.to_lowercase();
            // ファイルシステムのポリシーが、TLS のない接続を断り、IAM で許されたロールだけを通す
            let config = map(vec![
                ("FilesystemId", system),
                ("TransitEncryption", s("ENABLED")),
                (
                    "AuthorizationConfig",
                    map(vec![("AccessPointId", point), ("IAM", s("ENABLED"))]),
                ),
            ]);
            volumes.push(owned(
                &f.edge,
                map(vec![("Name", s(&name)), ("EFSVolumeConfiguration", config)]),
            ));
            let read_only = field("ReadOnly").unwrap_or(Val::Bool(false));
            mounts.push(owned(
                &f.edge,
                map(vec![
                    ("SourceVolume", s(&name)),
                    ("ContainerPath", path),
                    ("ReadOnly", read_only),
                ]),
            ));
            for id in &f.depends_on {
                if !depends_on.contains(id) {
                    depends_on.push(id.clone());
                }
            }
        }
        if here.public {
            // 公開の IP アドレスは、インターネットゲートウェイが VPC に付いてからでないと使えない
            depends_on.push(format!("{}GatewayAttachment", here.vpc_id));
        }
        let mut p = vec![
            ("Cluster", r(&cluster)),
            ("TaskDefinition", r(&task)),
            ("LaunchType", s("FARGATE")),
            ("DesiredCount", Val::Num(count)),
            (
                // 起動に失敗しつづけるときは、待ちつづけずに、作成を失敗にして元に戻す
                "DeploymentConfiguration",
                map(vec![(
                    "DeploymentCircuitBreaker",
                    map(vec![
                        ("Enable", Val::Bool(true)),
                        ("Rollback", Val::Bool(true)),
                    ]),
                )]),
            ),
            (
                "NetworkConfiguration",
                map(vec![("AwsvpcConfiguration", awsvpc)]),
            ),
        ];
        if !balancers.is_empty() {
            p.push(("LoadBalancers", list(balancers)));
        }
        out.add(cx.part(n, "AWS::ECS::Service", map(p)).after(depends_on));

        let part = |id: &str, typ, ja: &str, en: &str, props| {
            let comment = if cx.en {
                format!("{en} {title}")
            } else {
                format!("{title} {ja}")
            };
            Resource::new(id, typ, Group::Part, &n.id, &comment, props)
        };
        out.add(part(
            &cluster,
            "AWS::ECS::Cluster",
            "のクラスター",
            "Cluster for",
            map(vec![]),
        ));

        let mut container = vec![
            ("Name", s(CONTAINER)),
            ("Image", r(&image)),
            ("Essential", Val::Bool(true)),
            (
                "PortMappings",
                list(vec![map(vec![
                    ("ContainerPort", Val::Num(PORT)),
                    ("Protocol", s("tcp")),
                ])]),
            ),
        ];
        let vars: Vec<Val> = cx
            .envs(n)
            .into_iter()
            .map(|(name, value)| {
                // 線の印は、名前と値の組の全体に付けなおす
                let (edge, value) = match value {
                    Val::Owned(edge, inner) => (Some(edge), *inner),
                    other => (None, other),
                };
                let item = map(vec![("Name", s(&name)), ("Value", value)]);
                match edge {
                    Some(edge) => owned(&edge, item),
                    None => item,
                }
            })
            .collect();
        if !vars.is_empty() {
            container.push(("Environment", list(vars)));
        }
        if !mounts.is_empty() {
            container.push(("MountPoints", list(mounts)));
        }
        container.push((
            "LogConfiguration",
            map(vec![
                ("LogDriver", s("awslogs")),
                (
                    "Options",
                    map(vec![
                        ("awslogs-group", r(&logs)),
                        ("awslogs-region", r("AWS::Region")),
                        ("awslogs-stream-prefix", s(CONTAINER)),
                    ]),
                ),
            ]),
        ));
        let mut props = vec![
            ("RequiresCompatibilities", list(vec![s("FARGATE")])),
            // Fargate で使えるのは、タスクごとにネットワークの口を持つ形だけ
            ("NetworkMode", s("awsvpc")),
            ("Cpu", s(&cpu.to_string())),
            ("Memory", s(&memory.to_string())),
            ("ExecutionRoleArn", att(&execution_role, "Arn")),
            ("TaskRoleArn", att(&role, "Arn")),
            ("ContainerDefinitions", list(vec![map(container)])),
        ];
        if !volumes.is_empty() {
            props.push(("Volumes", list(volumes)));
        }
        let props = map(props);
        out.add(part(
            &task,
            "AWS::ECS::TaskDefinition",
            "のタスク定義",
            "Task definition for",
            props,
        ));
        out.add(part(
            &logs,
            "AWS::Logs::LogGroup",
            "のログの出力先",
            "Log group for",
            map(vec![]),
        ));

        let role_of = |id: &str, ja: &str, en: &str, props| {
            let comment = if cx.en {
                format!("{en} {title}")
            } else {
                format!("{title} {ja}")
            };
            Resource::new(
                id,
                "AWS::IAM::Role",
                Group::Permission,
                &n.id,
                &comment,
                props,
            )
        };
        // タスクロール：動いているコンテナが、ほかのリソースを使うときの権限。線のポリシーはここに付く
        out.add(role_of(
            &role,
            "のタスクロール",
            "Task role for",
            map(vec![("AssumeRolePolicyDocument", trust(true))]),
        ));
        out.add(role_of(
            &execution_role,
            "の実行ロール（イメージの取り出しとログ）",
            "Execution role (image pull and logs) for",
            map(vec![
                ("AssumeRolePolicyDocument", trust(false)),
                (
                    "ManagedPolicyArns",
                    list(vec![crate::ir::sub(
                        "arn:${AWS::Partition}:iam::aws:policy/service-role/AmazonECSTaskExecutionRolePolicy",
                    )]),
                ),
            ]),
        ));
        network::security_group(cx, n, out);
        // 公開の IP アドレスを持てるので、パブリックのサブネットなら外へ出られる
        network::notice_no_way_out(cx, n, out, true);
    }
}

/// ECS のタスクが引き受けるロールの、信頼ポリシー。
/// `scoped` なら、ほかのアカウントのタスクに使われないように、アカウントで絞る。
fn trust(scoped: bool) -> Val {
    let mut st = vec![
        ("Effect", s("Allow")),
        (
            "Principal",
            map(vec![("Service", s("ecs-tasks.amazonaws.com"))]),
        ),
        ("Action", s("sts:AssumeRole")),
    ];
    if scoped {
        st.push((
            "Condition",
            map(vec![(
                "StringEquals",
                map(vec![("aws:SourceAccount", r("AWS::AccountId"))]),
            )]),
        ));
    }
    document(vec![map(st)])
}

/// 項目「CPU」「メモリ」を、Fargate が受けつける組み合わせにする。返すのは CPU（単位は 1/1024 vCPU）とメモリ（MB）。
/// メモリが合わないときは、頼まれた量を下回らない、いちばん小さい値にする（上限を超えていれば、その CPU の最大）。
fn size(cx: &Ctx, n: &Node, title: &str, out: &mut Out) -> (i64, i64) {
    let label = n.text("cpu").map(str::trim).unwrap_or(SIZES[0].0);
    let found = SIZES.iter().find(|(name, ..)| *name == label).copied();
    let (label, cpu, min, max) = found.unwrap_or(SIZES[0]);
    let asked = n.number("memory", 512, 0, i64::MAX);
    let memory = if asked <= min {
        min
    } else if asked >= max {
        max
    } else {
        // 0.25 vCPU の 512 MB のほかは、1024 MB きざみ
        (asked + 1023) / 1024 * 1024
    };
    if memory != asked {
        out.notice(
            "adjusted",
            if cx.en {
                format!(
                    "Changed the memory of \"{title}\" from {asked} MB to {memory} MB. With {label}, Fargate only accepts {min} to {max} MB, in steps of 1024 MB."
                )
            } else {
                format!(
                    "「{title}」のメモリを {asked} MB から {memory} MB に合わせました。{label} のとき、Fargate が受けつけるのは {min}〜{max} MB（1024 MB きざみ）だけのためです。"
                )
            },
            vec![n.id.clone()],
        );
    }
    (cpu, memory)
}
