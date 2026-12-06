//! RDS（データベース）。VPC の中でしか動かない。2 つのアベイラビリティゾーンのサブネットに置かれるまで出ない。
//!
//! - PostgreSQL・MySQL：`{id}` が `AWS::RDS::DBInstance`
//! - Aurora：`{id}` が `AWS::RDS::DBCluster`、その中のインスタンスが `{id}Instance1`（マルチ AZ なら `{id}Instance2` も）
//! - どちらも `{id}SubnetGroup`・`{id}SecurityGroup` を出す
//!
//! パスワードはテンプレートに書かない。RDS が Secrets Manager に作って管理する（`ManageMasterUserPassword`）。
//! その秘密の ARN は `secret_arn` で引ける（インスタンスでもクラスターでも同じ属性）。
//! エンジンのバージョンは書かない（書かなければ、作るときの既定のバージョンになる）。
//! インターネットからは届かない設定（`PubliclyAccessible: false`）にする。
//!
//! 伝えてもらうこと（`cx.facts`）：
//! - `data-api`：Aurora のクラスターで Data API（`EnableHttpEndpoint`）を有効にする。値は使わない。
//!   使えるかどうかは、伝える側が `data_api` で確かめる（Aurora でないときは、伝えられても何もしない）

use super::Part;
use crate::ir::{Group, Resource, Val, att, list, map, r, s, zone};
use crate::model::Node;
use crate::network;
use crate::wire::{Ctx, Out, Wire, statement};

pub struct Def;

const CLASS: &str = "db.t4g.micro";
/// Aurora で使える、いちばん小さいサイズ。
const AURORA_CLASS: &str = "db.t4g.medium";
/// PostgreSQL・MySQL のストレージ（GiB）。gp3 の下限。図に項目がないので、いちばん小さくする。
const STORAGE: i64 = 20;

/// エンジンが Aurora か。Aurora のとき、`{id}` はクラスター（`AWS::RDS::DBCluster`）になる。
pub fn is_aurora(n: &Node) -> bool {
    engine(n).starts_with("aurora")
}

/// Data API を使えない理由。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NoDataApi {
    /// Aurora ではない。
    NotAurora,
    /// T 系のサイズ（Data API が対応していない）。
    Burstable,
}

/// このデータベースで、Data API（HTTP で SQL を送る入口）を使えるか。
/// Data API があるのは Aurora だけで、T 系のサイズ（db.t3・db.t4g）では使えない（AWS 側の制約）。
/// サイズは、項目の値ではなく、実際に出すもの（`class` が読みかえたあと）で確かめる。
pub fn data_api(n: &Node) -> Result<(), NoDataApi> {
    if !is_aurora(n) {
        return Err(NoDataApi::NotAurora);
    }
    if class(n).0.starts_with("db.t") {
        return Err(NoDataApi::Burstable);
    }
    Ok(())
}

/// 接続を受けるポート（PostgreSQL 系は 5432、MySQL 系は 3306）。
pub fn port(n: &Node) -> i64 {
    if engine(n).ends_with("mysql") {
        3306
    } else {
        5432
    }
}

/// RDS が管理する、管理者のパスワードの秘密の ARN。`lid` はデータベースの論理 ID。
pub fn secret_arn(lid: &str) -> Val {
    att(lid, "MasterUserSecret.SecretArn")
}

/// 項目「エンジン」を、CloudFormation の名前にする。知らない値は PostgreSQL。
fn engine(n: &Node) -> &'static str {
    match n.text("engine") {
        Some("MySQL") => "mysql",
        Some("Aurora PostgreSQL") => "aurora-postgresql",
        Some("Aurora MySQL") => "aurora-mysql",
        _ => "postgres",
    }
}

/// 管理者のユーザー名。`admin` は PostgreSQL では予約語で使えないので、エンジンごとの定番にする。
fn master(n: &Node) -> &'static str {
    if port(n) == 3306 { "admin" } else { "postgres" }
}

/// 項目「サイズ」。使えない値は直し、直す前の値を一緒に返す。
fn class(n: &Node) -> (String, Option<String>) {
    let aurora = is_aurora(n);
    let start = if aurora { AURORA_CLASS } else { CLASS };
    let raw = n.text("class").map(str::trim).unwrap_or("");
    if raw.is_empty() {
        return (start.to_string(), None);
    }
    let parts: Vec<&str> = raw.split('.').collect();
    if parts.len() != 3 || parts[0] != "db" {
        return (start.to_string(), Some(raw.to_string()));
    }
    let fixed = if aurora {
        fit(parts[1], parts[2])
    } else {
        raw.to_string()
    };
    let changed = fixed != raw;
    (fixed, changed.then(|| raw.to_string()))
}

/// Aurora で使えるサイズに合わせる（cfn-lint 1.61.0 の E3025 の一覧による）。
/// バースト型は db.t3・db.t4g の medium と large だけ。ほかに使えるのは、メモリ重視の系列（db.r…・db.x2g）。
/// 汎用の系列（db.m…）は使えない。`db.serverless` は、クラスターに容量の設定が要るので扱わない。
fn fit(family: &str, size: &str) -> String {
    if family.starts_with('r') || family == "x2g" {
        return format!("db.{family}.{size}");
    }
    if !family.starts_with('t') {
        return AURORA_CLASS.to_string();
    }
    let family = if family == "t3" { "t3" } else { "t4g" };
    let size = match size {
        "nano" | "micro" | "small" | "medium" => "medium",
        _ => "large",
    };
    format!("db.{family}.{size}")
}

impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Database")
    }

    /// サブネットグループは、2 つのアベイラビリティゾーンのサブネットがないと作れない。
    fn emits(&self, cx: &Ctx, n: &Node) -> bool {
        network::spread(cx, n).len() >= network::ZONES
    }

    fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
        let Some(here) = network::place(cx, n) else {
            return network::notice_unplaced(cx, n, out);
        };
        let subnets = network::spread(cx, n);
        if subnets.len() < network::ZONES {
            return network::notice_one_zone(cx, n, out);
        }
        let (id, title) = (cx.lid(&n.id), cx.title(&n.id));
        let (engine, aurora, multi) = (engine(n), is_aurora(n), n.flag("multiAz", false));
        let (class, replaced) = class(n);
        let group_id = format!("{id}SubnetGroup");

        let comment = if cx.en {
            format!("Subnets for {title}")
        } else {
            format!("{title} を置くサブネットの組")
        };
        // 説明は、あとから変えても作り直しにならないが、言葉によらず同じにしておく
        let props = map(vec![
            ("DBSubnetGroupDescription", s(&format!("Subnets for {id}"))),
            ("SubnetIds", list(subnets.iter().map(|i| r(i)).collect())),
        ]);
        out.add(Resource::new(
            &group_id,
            "AWS::RDS::DBSubnetGroup",
            Group::Part,
            &n.id,
            &comment,
            props,
        ));

        let guard = list(vec![att(&network::security_group_id(cx, n), "GroupId")]);
        // 管理者のパスワードは、RDS が Secrets Manager に作る。テンプレートにもパラメータにも書かない
        let login = [
            ("MasterUsername", s(master(n))),
            ("ManageMasterUserPassword", Val::Bool(true)),
        ];
        if aurora {
            let mut p = vec![("Engine", s(engine))];
            p.extend(login);
            p.extend([
                ("DBSubnetGroupName", r(&group_id)),
                ("VpcSecurityGroupIds", guard),
                ("Port", Val::Num(port(n))),
                ("StorageEncrypted", Val::Bool(true)),
            ]);
            if !cx.facts(n, "data-api").is_empty() && data_api(n).is_ok() {
                p.push(("EnableHttpEndpoint", Val::Bool(true)));
            }
            // 消してもデータを残す（2026-12-05 の判断。docs/decisions.md）（スナップショット）
            out.add(
                cx.part(n, "AWS::RDS::DBCluster", map(p))
                    .keep(Some("Snapshot"), Some("Snapshot")),
            );
            // 1 台めは置かれたサブネットのゾーン、2 台め（読み取り用。障害のときに昇格する）はもう片方のゾーン
            let zones = [here.zone, (here.zone + 1) % network::ZONES];
            for (i, z) in zones.iter().take(if multi { 2 } else { 1 }).enumerate() {
                let comment = match (cx.en, i) {
                    (true, 0) => format!("Instance of {title}"),
                    (true, _) => format!("Second instance of {title} (another zone)"),
                    (false, 0) => format!("{title} のインスタンス"),
                    (false, _) => format!("{title} の 2 台めのインスタンス（別のゾーン）"),
                };
                let props = map(vec![
                    ("DBClusterIdentifier", r(id)),
                    ("Engine", s(engine)),
                    ("DBInstanceClass", s(&class)),
                    ("AvailabilityZone", zone(*z)),
                    ("PubliclyAccessible", Val::Bool(false)),
                ]);
                out.add(Resource::new(
                    &format!("{id}Instance{}", i + 1),
                    "AWS::RDS::DBInstance",
                    Group::Part,
                    &n.id,
                    &comment,
                    props,
                ));
            }
        } else {
            let mut p = vec![
                ("Engine", s(engine)),
                ("DBInstanceClass", s(&class)),
                ("AllocatedStorage", s(&STORAGE.to_string())),
                ("StorageType", s("gp3")),
                ("StorageEncrypted", Val::Bool(true)),
            ];
            p.extend(login);
            p.extend([
                ("DBSubnetGroupName", r(&group_id)),
                ("VPCSecurityGroups", guard),
                ("Port", s(&port(n).to_string())),
                ("PubliclyAccessible", Val::Bool(false)),
                ("MultiAZ", Val::Bool(multi)),
            ]);
            if !multi {
                // 置かれたサブネットのゾーンに作る。マルチ AZ のときは、ゾーンを指定できない
                p.push(("AvailabilityZone", zone(here.zone)));
            }
            // 消してもデータを残す（2026-12-05 の判断。docs/decisions.md）（スナップショット）
            out.add(
                cx.part(n, "AWS::RDS::DBInstance", map(p))
                    .keep(Some("Snapshot"), Some("Snapshot")),
            );
        }
        network::security_group(cx, n, out);

        if let Some(from) = replaced {
            let why = match (cx.en, aurora) {
                (true, true) => {
                    "Aurora can use only some sizes (for the db.t family, medium and large)."
                }
                (true, false) => "The size must look like \"db.t4g.micro\".",
                (false, true) => {
                    "Aurora で使えるサイズは限られているためです（db.t の系列は medium と large だけ）。"
                }
                (false, false) => "サイズは「db.t4g.micro」のような形で書くためです。",
            };
            out.notice(
                "adjusted",
                if cx.en {
                    format!("Changed the size of \"{title}\" from {from} to {class}. {why}")
                } else {
                    format!("「{title}」のサイズを {from} から {class} に変えました。{why}")
                },
                vec![n.id.clone()],
            );
        }
        let user = master(n);
        let mut extras = vec![if cx.en {
            "a subnet group (subnets of the same VPC, one per zone)".to_string()
        } else {
            "サブネットグループ（同じ VPC の、ゾーンごとのサブネット）".to_string()
        }];
        if aurora {
            let count = if multi { 2 } else { 1 };
            extras.push(if cx.en {
                format!("{count} instance(s) inside the cluster")
            } else {
                format!("クラスターの中のインスタンス {count} 台")
            });
        } else {
            extras.push(if cx.en {
                format!("{STORAGE} GiB of storage")
            } else {
                format!("{STORAGE} GiB のストレージ")
            });
        }
        extras.push(if cx.en {
            format!("the admin user \"{user}\"")
        } else {
            format!("管理者のユーザー「{user}」")
        });
        let mut text = if cx.en {
            format!(
                "Added what \"{title}\" needs but the diagram does not show: {}. The password is not written in the template; RDS creates it in Secrets Manager and manages it. The engine version is not set, so the default version at creation is used.",
                extras.join("; ")
            )
        } else {
            format!(
                "「{title}」に、動かすのに要るが図にないものを足しました：{}。パスワードはテンプレートに書かず、RDS が Secrets Manager に作って管理します。エンジンのバージョンは指定していないので、作るときの既定のバージョンになります。",
                extras.join("、")
            )
        };
        if here.public {
            text += if cx.en {
                " It is in a public subnet, but it is set so that it cannot be reached from the internet."
            } else {
                "パブリックのサブネットにありますが、インターネットからは届かない設定にしています。"
            };
        }
        out.notice("adjusted", text, vec![n.id.clone()]);
    }

    /// 処理の部品 → データベース：ネットワークの穴、接続先の環境変数、パスワード（秘密の値）を読む権限。
    fn incoming(&self, cx: &Ctx, w: &Wire, out: &mut Out) {
        if let Err(why) = network::open(cx, w, out, port(w.dst)) {
            return network::notice_blocked(cx, w, out, why);
        }
        let z = &w.z;
        // データベースの中の権限（読むだけ・書くだけ）は IAM では分けられない。どちらの線でも、接続にパスワードが要る
        let st = statement(&["secretsmanager:GetSecretValue"], secret_arn(z));
        w.policy(out, w.src, w.verbs(), vec![st]);
        w.env(out, "DB_HOST", att(z, "Endpoint.Address"));
        w.env(out, "DB_PORT", att(z, "Endpoint.Port"));
        if is_aurora(w.dst) && w.dst.flag("multiAz", false) {
            w.env(out, "DB_READER_HOST", att(z, "ReadEndpoint.Address"));
        }
        w.env(out, "DB_SECRET_ARN", secret_arn(z));
        notice_secret_out_of_reach(cx, w, out);
    }
}

/// パスワードは Secrets Manager（VPC の外）から読む。source に外への出口がないときに知らせる。
/// 出口を勝手に足すことはしない。線のコードはそのまま出す。
fn notice_secret_out_of_reach(cx: &Ctx, w: &Wire, out: &mut Out) {
    let Some(from) = network::place(cx, w.src) else {
        return;
    };
    // パブリックのサブネットのコンテナやサーバーは、公開の IP アドレスを持てば出られる。持つかはここからは分からないので、知らせない
    if from.nat.is_some() || (from.public && w.src.kind != "lambda") {
        return;
    }
    let (a, z) = (cx.title(&w.src.id), cx.title(&w.dst.id));
    let text = if cx.en {
        format!(
            "\"{a}\" cannot read the password of \"{z}\" yet. The password is kept in Secrets Manager, which is reached by going out of the VPC, and \"{a}\" has no way out. Place a NAT gateway in a public subnet, or set up a VPC endpoint for Secrets Manager."
        )
    } else {
        format!(
            "「{a}」は、まだ「{z}」のパスワードを読めません。パスワードは VPC の外の Secrets Manager にあり、「{a}」には外への出口がないためです。パブリックのサブネットに NAT ゲートウェイを置くか、Secrets Manager の VPC エンドポイントを用意してください。"
        )
    };
    out.notice("pending", text, vec![w.src.id.clone(), w.edge.id.clone()]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db(engine: &str, class: Option<&str>) -> Node {
        let mut props = vec![format!("\"engine\": \"{engine}\"")];
        if let Some(class) = class {
            props.push(format!("\"class\": \"{class}\""));
        }
        let text = format!(
            "{{\"id\": \"rds-1\", \"kind\": \"rds\", \"props\": {{{}}}}}",
            props.join(", ")
        );
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn data_api_は_実際に出すサイズで確かめる() {
        assert_eq!(
            data_api(&db("PostgreSQL", Some("db.r6g.large"))),
            Err(NoDataApi::NotAurora)
        );
        assert_eq!(data_api(&db("Aurora MySQL", Some("db.r6g.large"))), Ok(()));
        assert_eq!(
            data_api(&db("Aurora PostgreSQL", Some("db.x2g.large"))),
            Ok(())
        );
        // 初期値、T 系、T 系に読みかえられるもの（汎用の系列、形の違う値）
        for class in [
            None,
            Some("db.t3.medium"),
            Some("db.m5.large"),
            Some("large"),
            Some(" "),
        ] {
            let n = db("Aurora PostgreSQL", class);
            assert_eq!(data_api(&n), Err(NoDataApi::Burstable), "{class:?}");
            assert!(super::class(&n).0.starts_with("db.t"));
        }
    }
}
