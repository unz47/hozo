//! 危険箇所のルール（ステップ 3）。図の部品と線と入れ子だけを見て、その場で判定する。
//!
//! - 「危険」（`danger`）：だれでも中身を読める・暗号化なしで流れる、など、そのまま本番に出すと事故になるもの
//! - 「注意」（`caution`）：用途によっては正しいが、意図していなければ直したほうがよいもの
//!
//! どのルールも、必ず「なぜ危ないか」と「どう直すか」を一緒に返す（責めない言い方で）。
//! 部品がまだコードに出ない状態でも判定する（図が正で、図のほうを直してもらうため）。
//!
//! もう 1 段、できあがったリソース（詳細設計で書いた値も入ったもの）を、Checkov と同じ観点で見る（`check_resources`）。
//! エンジンは初期値で暗号化などを入れているので、ここで見つかるのは、多くは詳細設計の値で守りを外したとき。
//! 最初の図にある部品（S3・DynamoDB など）に、初期値のままで印が並ぶルール（バージョニング、PITR など）は入れていない。
//! 印が並ぶと、警告が読まれなくなるため。網羅的な検査は、書き出したファイルを Checkov にかけてもらう（画面で案内する）。

use crate::ir::{Resource, Val};
use crate::model::{Edge, Graph, Node};
use serde::Serialize;

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Finding {
    /// ルールの名前（画面には出さない。テストと、あとで Checkov と対応づけるため）。
    pub rule: &'static str,
    /// `danger` か `caution`。
    pub level: &'static str,
    /// 対象の部品（と線）の ID。先頭が主な部品。
    pub ids: Vec<String>,
    pub title: String,
    pub why: String,
    pub fix: String,
}

struct Rule {
    rule: &'static str,
    level: &'static str,
    /// 日本語と英語の（見出し、なぜ、どう直す）。`{name}` は部品の呼び名に置きかえる。
    ja: [&'static str; 3],
    en: [&'static str; 3],
}

const S3_PUBLIC: Rule = Rule {
    rule: "s3-public-access",
    level: "danger",
    ja: [
        "公開ブロックがオフです",
        "「{name}」の中身を、設定ひとつでだれでも読めるようになります。公開ブロックは、その誤りを止める最後の守りです。",
        "詳細の「公開ブロック」をオンにしてください。配信したいときは、CloudFront からつなぐと、バケットを公開せずに届けられます。",
    ],
    en: [
        "Block public access is off",
        "Anyone could read \"{name}\" after a single setting change. Blocking public access is the last guard against that mistake.",
        "Turn on \"Block public\" in the details. To serve files, connect CloudFront to it; it delivers without making the bucket public.",
    ],
};

const CLOUDFRONT_HTTP: Rule = Rule {
    rule: "cloudfront-http",
    level: "danger",
    ja: [
        "暗号化なしの HTTP でも届きます",
        "「{name}」へのアクセスが、途中で読まれたり書きかえられたりするおそれがあります。",
        "詳細の「HTTPS のみ」をオンにしてください。HTTP で来たアクセスは、HTTPS へ転送されます。",
    ],
    en: [
        "Also serves plain HTTP",
        "Traffic to \"{name}\" could be read or altered on the way.",
        "Turn on \"HTTPS only\" in the details. HTTP requests are then redirected to HTTPS.",
    ],
};

const ALB_HTTP: Rule = Rule {
    rule: "alb-http",
    level: "danger",
    ja: [
        "インターネットから HTTP で受けます",
        "「{name}」は証明書がないので、暗号化なしの HTTP（80 番）で受けます。通信が途中で読まれるおそれがあります。",
        "手前に CloudFront を置いて HTTPS で受けるか、外から使わないなら詳細の「向き」を「内部」にしてください。",
    ],
    en: [
        "Accepts plain HTTP from the internet",
        "\"{name}\" has no certificate, so it listens on plain HTTP (port 80). Traffic could be read on the way.",
        "Put CloudFront in front of it to accept HTTPS, or set \"Scheme\" to \"Internal\" if it is not used from outside.",
    ],
};

const ALB_BEHIND_CLOUDFRONT: Rule = Rule {
    rule: "alb-http-origin",
    level: "caution",
    ja: [
        "CloudFront からは HTTP で届きます",
        "「{name}」と CloudFront のあいだは、暗号化なしの HTTP です。ロードバランサーにじかに来るアクセスも受けます。",
        "証明書を指定できるようになるまでは、この形のまま使えます。機密の情報を流すなら、HTTPS の入口（API Gateway など）を検討してください。",
    ],
    en: [
        "CloudFront reaches it over HTTP",
        "Traffic between CloudFront and \"{name}\" is plain HTTP, and the load balancer still accepts direct requests.",
        "This is fine until certificates can be set. For sensitive data, consider an HTTPS entry such as API Gateway.",
    ],
};

const API_OPEN: Rule = Rule {
    rule: "apigw-no-auth",
    level: "caution",
    ja: [
        "だれでも呼べる API です",
        "「{name}」は認証なしなので、URL を知っていればだれでも呼べます。つないだ先の処理や費用も、外から動かせます。",
        "公開の API でなければ、Cognito へ線を引くか、詳細の「認証」を IAM か JWT にしてください。",
    ],
    en: [
        "Anyone can call this API",
        "\"{name}\" has no auth, so anyone with the URL can call it, and run what it connects to at your cost.",
        "Unless it is meant to be public, connect it to Cognito, or set \"Auth\" to IAM or JWT in the details.",
    ],
};

const APPSYNC_KEY: Rule = Rule {
    rule: "appsync-api-key",
    level: "caution",
    ja: [
        "API キーだけで呼べます",
        "「{name}」は API キーを知っていればだれでも呼べます。キーはアプリに埋めこまれるので、隠せません。",
        "利用者ごとに分けたいときは、詳細の「認証」を Cognito にして、Cognito へ線を引いてください。",
    ],
    en: [
        "Callable with just an API key",
        "Anyone with the API key can call \"{name}\". The key ships inside the app, so it cannot stay secret.",
        "To tell users apart, set \"Auth\" to Cognito in the details and connect it to Cognito.",
    ],
};

const COGNITO_MFA: Rule = Rule {
    rule: "cognito-no-mfa",
    level: "caution",
    ja: [
        "多要素認証がオフです",
        "「{name}」では、パスワードが漏れるとそのままサインインされます。",
        "詳細の「多要素認証」をオンにしてください。認証アプリのワンタイムコードが使えるようになります。",
    ],
    en: [
        "MFA is off",
        "In \"{name}\", a leaked password is enough to sign in.",
        "Turn on \"MFA\" in the details. Users can then sign in with one-time codes from an authenticator app.",
    ],
};

const EFS_PLAIN: Rule = Rule {
    rule: "efs-unencrypted",
    level: "danger",
    ja: [
        "保存時の暗号化がオフです",
        "「{name}」のファイルが、暗号化されずにディスクに残ります。あとから暗号化に切り替えることはできません。",
        "詳細の「暗号化」をオンにしてください。追加の費用はかかりません。",
    ],
    en: [
        "Encryption at rest is off",
        "Files in \"{name}\" are stored unencrypted, and this cannot be changed later.",
        "Turn on \"Encryption\" in the details. It costs nothing extra.",
    ],
};

const WAF_EMPTY: Rule = Rule {
    rule: "waf-no-rules",
    level: "caution",
    ja: [
        "ルールがありません",
        "「{name}」には防ぐルールが 1 つもないので、つないだ入口を何からも守りません。",
        "詳細の「標準のルール」をオンにしてください。よくある攻撃と、悪いと分かっている IP を止めるルールが入ります。",
    ],
    en: [
        "Has no rules",
        "\"{name}\" has no rules, so it protects nothing it is attached to.",
        "Turn on \"Managed rules\" in the details. It adds rules against common attacks and known bad IPs.",
    ],
};

const PUBLIC_IP: Rule = Rule {
    rule: "public-ip",
    level: "caution",
    ja: [
        "公開 IP が付きます",
        "「{name}」はパブリックのサブネットにあるので、インターネット上のアドレスを持ちます。いまは内向きを閉じていますが、設定を誤ると外から届きます。",
        "外から直接使わないなら、プライベートのサブネットへ移し、同じ VPC に NAT ゲートウェイを置いてください。",
    ],
    en: [
        "Gets a public IP",
        "\"{name}\" is in a public subnet, so it has an internet address. Inbound traffic is closed for now, but one wrong setting opens it.",
        "If it is not used directly from outside, move it to a private subnet and add a NAT gateway to the same VPC.",
    ],
};

const DB_PUBLIC_SUBNET: Rule = Rule {
    rule: "data-in-public-subnet",
    level: "caution",
    ja: [
        "パブリックのサブネットにあります",
        "「{name}」は公開していませんが、インターネットへの道があるサブネットに置かれています。データを持つ部品は、外から遠い場所に置くのが基本です。",
        "プライベートのサブネットへ移してください。",
    ],
    en: [
        "Sits in a public subnet",
        "\"{name}\" is not public, but its subnet has a route to the internet. Parts that hold data belong far from the outside.",
        "Move it to a private subnet.",
    ],
};

const RDS_PLAIN: Rule = Rule {
    rule: "rds-unencrypted",
    level: "danger",
    ja: [
        "保存時の暗号化がオフです",
        "「{name}」のデータとバックアップが、暗号化されずにディスクに残ります。あとから暗号化に切り替えるには、作り直しが要ります。",
        "詳細設計の StorageEncrypted を消すか、true にしてください。",
    ],
    en: [
        "Encryption at rest is off",
        "Data and backups of \"{name}\" are stored unencrypted. Turning it on later requires rebuilding the database.",
        "Remove StorageEncrypted from the detailed settings, or set it to true.",
    ],
};

const RDS_PUBLIC: Rule = Rule {
    rule: "rds-public",
    level: "danger",
    ja: [
        "インターネットから届く設定です",
        "「{name}」に公開のアドレスが付き、セキュリティグループを誤ると、外からデータベースに届きます。",
        "詳細設計の PubliclyAccessible を消すか、false にしてください。使う部品からは、線でつなげば届きます。",
    ],
    en: [
        "Reachable from the internet",
        "\"{name}\" gets a public address. With one wrong security group rule, the database is reachable from outside.",
        "Remove PubliclyAccessible from the detailed settings, or set it to false. Parts connected by lines can still reach it.",
    ],
};

const RDS_SINGLE_AZ: Rule = Rule {
    rule: "rds-single-az",
    level: "caution",
    ja: [
        "1 つのゾーンだけで動きます",
        "「{name}」は、そのゾーンに障害が起きると止まります。試しに使うなら、このままで構いません。",
        "本番で使うなら、詳細の「マルチ AZ」をオンにしてください。費用はおよそ 2 倍になります。",
    ],
    en: [
        "Runs in a single zone",
        "\"{name}\" stops if its zone has an outage. This is fine for trying things out.",
        "For production, turn on \"Multi-AZ\" in the details. It roughly doubles the cost.",
    ],
};

const EC2_IMDS: Rule = Rule {
    rule: "ec2-imdsv1",
    level: "danger",
    ja: [
        "古い形のメタデータの読み方を許しています",
        "「{name}」では、トークンなしでメタデータ（ロールの鍵を含む）を読めます。サーバーの中の処理をだまされると、鍵を盗まれるおそれがあります。",
        "詳細設計の MetadataOptions の HttpTokens を required にしてください（初期値）。",
    ],
    en: [
        "Allows the old way to read metadata",
        "\"{name}\" serves its metadata, including the role's keys, without a token. If code on the server is tricked into fetching it, the keys can be stolen.",
        "Set HttpTokens under MetadataOptions to required in the detailed settings (the default).",
    ],
};

const STORE_PLAIN: Rule = Rule {
    rule: "store-unencrypted",
    level: "danger",
    ja: [
        "暗号化がオフです",
        "「{name}」のデータが、暗号化されずに保存されるか、暗号化されずに流れます。",
        "詳細設計で書いた、暗号化をオフにする値（{keys}）を消してください。",
    ],
    en: [
        "Encryption is off",
        "Data in \"{name}\" is stored or sent without encryption.",
        "Remove the values in the detailed settings that turn encryption off ({keys}).",
    ],
};

const OPEN_PORT: Rule = Rule {
    rule: "sg-open-port",
    level: "danger",
    ja: [
        "インターネット全体にポートを開けています",
        "「{name}」は、0.0.0.0/0 からポート {keys} を受けます。SSH やデータベースのポートなら、世界中から試されます。",
        "詳細設計で足した受け入れを消すか、相手を自分の IP などに絞ってください。部品どうしは、線でつなげば通れます。",
    ],
    en: [
        "Opens a port to the whole internet",
        "\"{name}\" accepts port {keys} from 0.0.0.0/0. SSH or database ports get probed from everywhere.",
        "Remove the inbound rule added in the detailed settings, or limit it to your own IP. Connected parts can already reach each other.",
    ],
};

const IAM_ALL: Rule = Rule {
    rule: "iam-admin",
    level: "danger",
    ja: [
        "何でもできる権限があります",
        "「{name}」に、すべての操作（Action: \"*\"）を許す権限が付いています。処理が乗っ取られると、アカウントの中の何でも消せます。",
        "詳細設計で書いた権限を消してください。図の線が、要る操作だけを許す権限を作ります。",
    ],
    en: [
        "Has permission to do anything",
        "\"{name}\" is allowed every action (Action: \"*\"). If it is taken over, anything in the account can be deleted.",
        "Remove the permissions written in the detailed settings. The lines in the diagram grant only the actions that are needed.",
    ],
};

fn finding(r: &Rule, en: bool, n: &Node, extra: Vec<String>) -> Finding {
    let name = if n.title.trim().is_empty() {
        n.kind.as_str()
    } else {
        n.title.trim()
    };
    let [title, why, fix] = if en { r.en } else { r.ja };
    let mut ids = vec![n.id.clone()];
    ids.extend(extra);
    Finding {
        rule: r.rule,
        level: r.level,
        ids,
        title: title.to_string(),
        why: why.replace("{name}", name),
        fix: fix.to_string(),
    }
}

/// 図の中の危険箇所。危険を先に、同じ重さなら図の順に並べる。
pub fn check(g: &Graph) -> Vec<Finding> {
    let en = g.lang == "en";
    let node = |id: &str| g.nodes.iter().find(|n| n.id == id);
    let out_edges =
        |n: &Node| -> Vec<&Edge> { g.edges.iter().filter(|e| e.source == n.id).collect() };
    let in_edges =
        |n: &Node| -> Vec<&Edge> { g.edges.iter().filter(|e| e.target == n.id).collect() };
    let kind_of = |id: &str| node(id).map(|n| n.kind.as_str()).unwrap_or("");
    let public_subnet = |n: &Node| {
        n.parent
            .as_deref()
            .and_then(node)
            .is_some_and(|p| p.kind == "subnet" && p.text("scope") == Some("パブリック"))
    };

    let mut found = Vec::new();
    for n in &g.nodes {
        match n.kind.as_str() {
            "s3" if !n.flag("block", true) => found.push(finding(&S3_PUBLIC, en, n, vec![])),
            "cloudfront" if !n.flag("https", true) => {
                found.push(finding(&CLOUDFRONT_HTTP, en, n, vec![]))
            }
            "alb" if n.text("scheme") != Some("内部") => {
                let fronts: Vec<String> = in_edges(n)
                    .into_iter()
                    .filter(|e| kind_of(&e.source) == "cloudfront")
                    .map(|e| e.id.clone())
                    .collect();
                if fronts.is_empty() {
                    found.push(finding(&ALB_HTTP, en, n, vec![]));
                } else {
                    found.push(finding(&ALB_BEHIND_CLOUDFRONT, en, n, fronts));
                }
            }
            "apigw" => {
                let cognito = out_edges(n).iter().any(|e| kind_of(&e.target) == "cognito");
                let auth = n.text("auth").unwrap_or("なし");
                let routes: Vec<String> = out_edges(n)
                    .into_iter()
                    .filter(|e| kind_of(&e.target) != "cognito")
                    .map(|e| e.id.clone())
                    .collect();
                if auth == "なし" && !cognito && !routes.is_empty() {
                    found.push(finding(&API_OPEN, en, n, routes));
                }
            }
            "appsync" => {
                let cognito = out_edges(n).iter().any(|e| kind_of(&e.target) == "cognito");
                if n.text("auth").unwrap_or("API キー") == "API キー" && !cognito {
                    found.push(finding(&APPSYNC_KEY, en, n, vec![]));
                }
            }
            "cognito" if !n.flag("mfa", false) => found.push(finding(&COGNITO_MFA, en, n, vec![])),
            "efs" if !n.flag("encrypted", true) => found.push(finding(&EFS_PLAIN, en, n, vec![])),
            "waf" if !n.flag("managed", true) => found.push(finding(&WAF_EMPTY, en, n, vec![])),
            "ec2" | "ecs" if public_subnet(n) => found.push(finding(&PUBLIC_IP, en, n, vec![])),
            "rds" | "elasticache" | "opensearch" | "efs" if public_subnet(n) => {
                found.push(finding(&DB_PUBLIC_SUBNET, en, n, vec![]))
            }
            _ => {}
        }
        // efs は暗号化と置き場所の両方を見る（上の match は 1 つしか通らないため）
        if n.kind == "efs" && !n.flag("encrypted", true) && public_subnet(n) {
            found.push(finding(&DB_PUBLIC_SUBNET, en, n, vec![]));
        }
    }
    // 危険を先に（並べかえは安定なので、同じ重さの中では図の順のまま）
    found.sort_by_key(|f| f.level != "danger");
    found
}

fn peel(v: &Val) -> &Val {
    match v {
        Val::Owned(_, inner) => peel(inner),
        other => other,
    }
}

/// `A.B` の道すじで値を引く。
fn get<'v>(v: &'v Val, path: &str) -> Option<&'v Val> {
    path.split('.').try_fold(v, |v, key| match peel(v) {
        Val::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
        _ => None,
    })
}

/// 偽と書いてあるか（`false` か `"false"`）。書いていなければ偽ではない。
fn off(v: &Val, path: &str) -> bool {
    matches!(get(v, path).map(peel), Some(Val::Bool(false)))
        || matches!(get(v, path).map(peel), Some(Val::Str(t)) if t == "false")
}

fn on(v: &Val, path: &str) -> bool {
    matches!(get(v, path).map(peel), Some(Val::Bool(true)))
        || matches!(get(v, path).map(peel), Some(Val::Str(t)) if t == "true")
}

fn text_of(v: Option<&Val>) -> Option<String> {
    match v.map(peel)? {
        Val::Str(t) => Some(t.clone()),
        Val::Num(n) => Some(n.to_string()),
        _ => None,
    }
}

/// すべての操作を許すステートメントがあるか。
fn allows_all(doc: &Val) -> bool {
    let statements = match get(doc, "Statement").map(peel) {
        Some(Val::List(items)) => items.iter().collect::<Vec<_>>(),
        Some(one @ Val::Map(_)) => vec![one],
        _ => return false,
    };
    statements.into_iter().any(|st| {
        let allow = text_of(get(st, "Effect")).as_deref() == Some("Allow");
        let all = match get(st, "Action").map(peel) {
            Some(Val::Str(a)) => a == "*",
            Some(Val::List(items)) => items
                .iter()
                .any(|a| matches!(peel(a), Val::Str(t) if t == "*")),
            _ => false,
        };
        allow && all
    })
}

/// `{keys}` も置きかえる。
fn finding_with(r: &Rule, en: bool, n: &Node, keys: &str) -> Finding {
    let mut f = finding(r, en, n, vec![]);
    f.why = f.why.replace("{keys}", keys);
    f.fix = f.fix.replace("{keys}", keys);
    f
}

/// できあがったリソースを、Checkov と同じ観点で見る。図の段階で見つけたもの（同じルール・同じ部品）は重ねない。
pub fn check_resources(g: &Graph, resources: &[Resource], found: &mut Vec<Finding>) {
    let en = g.lang == "en";
    let node = |id: &str| g.nodes.iter().find(|n| n.id == id);
    // リソースのもとになった部品。線から来たものは、線の出どころ（権限）か行き先（受け入れ）の部品
    let owner = |r: &Resource, to_target: bool| -> Option<&Node> {
        r.owners.iter().find_map(|o| {
            node(o).or_else(|| {
                let e = g.edges.iter().find(|e| &e.id == o)?;
                node(if to_target { &e.target } else { &e.source })
            })
        })
    };
    let add = |f: Finding, found: &mut Vec<Finding>| {
        if !found
            .iter()
            .any(|x| x.rule == f.rule && x.ids.first() == f.ids.first())
        {
            found.push(f);
        }
    };
    for r in resources {
        let p = &r.props;
        let Some(n) = owner(r, r.typ.ends_with("SecurityGroupIngress")) else {
            continue;
        };
        match r.typ {
            "AWS::S3::Bucket" => {
                let block = [
                    "BlockPublicAcls",
                    "BlockPublicPolicy",
                    "IgnorePublicAcls",
                    "RestrictPublicBuckets",
                ];
                if block
                    .iter()
                    .any(|k| off(p, &format!("PublicAccessBlockConfiguration.{k}")))
                {
                    add(finding(&S3_PUBLIC, en, n, vec![]), found);
                }
            }
            "AWS::EFS::FileSystem" if off(p, "Encrypted") => {
                add(finding(&EFS_PLAIN, en, n, vec![]), found)
            }
            "AWS::RDS::DBInstance" | "AWS::RDS::DBCluster" => {
                if off(p, "StorageEncrypted") {
                    add(finding(&RDS_PLAIN, en, n, vec![]), found);
                }
                if on(p, "PubliclyAccessible") {
                    add(finding(&RDS_PUBLIC, en, n, vec![]), found);
                }
                // Aurora は、インスタンスの数でゾーンが決まる（クラスターのインスタンスは、このルールでは見ない）
                if r.typ == "AWS::RDS::DBInstance"
                    && get(p, "DBClusterIdentifier").is_none()
                    && !on(p, "MultiAZ")
                {
                    add(finding(&RDS_SINGLE_AZ, en, n, vec![]), found);
                }
            }
            "AWS::EC2::Instance" => {
                let tokens = text_of(get(p, "MetadataOptions.HttpTokens"));
                if tokens.as_deref() != Some("required") {
                    add(finding(&EC2_IMDS, en, n, vec![]), found);
                }
            }
            "AWS::ElastiCache::ReplicationGroup"
            | "AWS::ElastiCache::CacheCluster"
            | "AWS::OpenSearchService::Domain"
            | "AWS::SQS::Queue" => {
                let keys = [
                    "AtRestEncryptionEnabled",
                    "TransitEncryptionEnabled",
                    "EncryptionAtRestOptions.Enabled",
                    "NodeToNodeEncryptionOptions.Enabled",
                    "DomainEndpointOptions.EnforceHTTPS",
                    "SqsManagedSseEnabled",
                ];
                let hit: Vec<&str> = keys.into_iter().filter(|k| off(p, k)).collect();
                if !hit.is_empty() {
                    add(finding_with(&STORE_PLAIN, en, n, &hit.join(", ")), found);
                }
            }
            "AWS::EC2::SecurityGroup" | "AWS::EC2::SecurityGroupIngress" => {
                let rules: Vec<&Val> = if r.typ == "AWS::EC2::SecurityGroup" {
                    match get(p, "SecurityGroupIngress").map(peel) {
                        Some(Val::List(items)) => items.iter().collect(),
                        _ => Vec::new(),
                    }
                } else {
                    vec![p]
                };
                for rule in rules {
                    let anywhere = ["CidrIp", "CidrIpv6"].iter().any(|k| {
                        matches!(text_of(get(rule, k)).as_deref(), Some("0.0.0.0/0" | "::/0"))
                    });
                    if !anywhere {
                        continue;
                    }
                    let all = text_of(get(rule, "IpProtocol")).as_deref() == Some("-1");
                    let (from, to) = (text_of(get(rule, "FromPort")), text_of(get(rule, "ToPort")));
                    // ウェブの入口（80・443）は、ほかのルール（HTTP で受ける、など）が見る
                    let web = !all && from == to && matches!(from.as_deref(), Some("80" | "443"));
                    if web {
                        continue;
                    }
                    let ports = match (all, from, to) {
                        (true, ..) => {
                            if en {
                                "all".to_string()
                            } else {
                                "すべて".to_string()
                            }
                        }
                        (_, Some(a), Some(b)) if a == b => a,
                        (_, Some(a), Some(b)) => format!("{a}-{b}"),
                        _ => "?".to_string(),
                    };
                    add(finding_with(&OPEN_PORT, en, n, &ports), found);
                }
            }
            "AWS::IAM::Role" | "AWS::IAM::Policy" => {
                let docs: Vec<&Val> = match r.typ {
                    "AWS::IAM::Policy" => get(p, "PolicyDocument").into_iter().collect(),
                    _ => match get(p, "Policies").map(peel) {
                        Some(Val::List(items)) => items
                            .iter()
                            .filter_map(|i| get(i, "PolicyDocument"))
                            .collect(),
                        _ => Vec::new(),
                    },
                };
                let admin = match get(p, "ManagedPolicyArns").map(peel) {
                    Some(Val::List(items)) => items.iter().any(|a| {
                        matches!(peel(a), Val::Str(t) | Val::Sub(t) if t.ends_with("/AdministratorAccess"))
                    }),
                    _ => false,
                };
                if admin || docs.into_iter().any(allows_all) {
                    add(finding(&IAM_ALL, en, n, vec![]), found);
                }
            }
            _ => {}
        }
    }
    found.sort_by_key(|f| f.level != "danger");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(json: &str) -> Graph {
        serde_json::from_str(json).unwrap()
    }

    fn rules(g: &Graph) -> Vec<&'static str> {
        check(g).iter().map(|f| f.rule).collect()
    }

    #[test]
    fn 初期値のままの部品は_危険にならない() {
        let g = graph(
            r#"{"nodes":[
              {"id":"s3-1","kind":"s3","title":"","props":{"block":true}},
              {"id":"cloudfront-1","kind":"cloudfront","title":"","props":{"https":true}},
              {"id":"efs-1","kind":"efs","title":"","props":{"encrypted":true}},
              {"id":"waf-1","kind":"waf","title":"","props":{"managed":true}}
            ],"edges":[]}"#,
        );
        assert!(check(&g).is_empty());
    }

    #[test]
    fn 公開ブロックをオフにしたバケットは_危険で_理由と直し方が付く() {
        let g = graph(
            r#"{"nodes":[{"id":"s3-1","kind":"s3","title":"写真","props":{"block":false}}],"edges":[]}"#,
        );
        let f = &check(&g)[0];
        assert_eq!((f.rule, f.level), ("s3-public-access", "danger"));
        assert!(f.why.contains("写真"));
        assert!(f.fix.contains("公開ブロック"));
    }

    #[test]
    fn インターネット向けのロードバランサーは_手前の_cloudfront_で重さが変わる() {
        let alone =
            graph(r#"{"nodes":[{"id":"alb-1","kind":"alb","title":"","props":{}}],"edges":[]}"#);
        assert_eq!(check(&alone)[0].level, "danger");
        let fronted = graph(
            r#"{"nodes":[
              {"id":"alb-1","kind":"alb","title":"","props":{}},
              {"id":"cloudfront-1","kind":"cloudfront","title":"","props":{}}
            ],"edges":[{"id":"e1","source":"cloudfront-1","target":"alb-1"}]}"#,
        );
        let f = &check(&fronted)[0];
        assert_eq!((f.rule, f.level), ("alb-http-origin", "caution"));
        assert_eq!(f.ids, ["alb-1", "e1"]);
        let internal = graph(
            r#"{"nodes":[{"id":"alb-1","kind":"alb","title":"","props":{"scheme":"内部"}}],"edges":[]}"#,
        );
        assert!(check(&internal).is_empty());
    }

    #[test]
    fn 認証なしの_api_は_線があり_cognito_がないときだけ注意() {
        let bare = graph(
            r#"{"nodes":[{"id":"apigw-1","kind":"apigw","title":"","props":{"auth":"なし"}}],"edges":[]}"#,
        );
        assert!(check(&bare).is_empty());
        let open = graph(
            r#"{"nodes":[
              {"id":"apigw-1","kind":"apigw","title":"","props":{"auth":"なし"}},
              {"id":"lambda-1","kind":"lambda","title":"","props":{}}
            ],"edges":[{"id":"e1","source":"apigw-1","target":"lambda-1"}]}"#,
        );
        assert_eq!(rules(&open), ["apigw-no-auth"]);
        let guarded = graph(
            r#"{"nodes":[
              {"id":"apigw-1","kind":"apigw","title":"","props":{"auth":"なし"}},
              {"id":"lambda-1","kind":"lambda","title":"","props":{}},
              {"id":"cognito-1","kind":"cognito","title":"","props":{"mfa":true}}
            ],"edges":[
              {"id":"e1","source":"apigw-1","target":"lambda-1"},
              {"id":"e2","source":"apigw-1","target":"cognito-1"}
            ]}"#,
        );
        assert!(check(&guarded).is_empty());
    }

    #[test]
    fn パブリックのサブネットに置いた部品は_注意() {
        let g = graph(
            r#"{"nodes":[
              {"id":"vpc-1","kind":"vpc","title":"","props":{}},
              {"id":"subnet-1","kind":"subnet","title":"","parent":"vpc-1","props":{"scope":"パブリック"}},
              {"id":"ec2-1","kind":"ec2","title":"","parent":"subnet-1","props":{}},
              {"id":"rds-1","kind":"rds","title":"","parent":"subnet-1","props":{}}
            ],"edges":[]}"#,
        );
        assert_eq!(rules(&g), ["public-ip", "data-in-public-subnet"]);
    }

    #[test]
    fn 危険が先に並び_英語でも出る() {
        let g = graph(
            r#"{"lang":"en","nodes":[
              {"id":"cognito-1","kind":"cognito","title":"","props":{}},
              {"id":"s3-1","kind":"s3","title":"","props":{"block":false}}
            ],"edges":[]}"#,
        );
        let found = check(&g);
        assert_eq!(found[0].level, "danger");
        assert_eq!(found[1].rule, "cognito-no-mfa");
        assert!(found[0].title.starts_with("Block public access"));
    }

    fn all(json: &str) -> Vec<&'static str> {
        let g = graph(json);
        let built = crate::build::build(&g);
        let mut found = check(&g);
        check_resources(&g, &built.resources, &mut found);
        found.iter().map(|f| f.rule).collect()
    }

    #[test]
    fn 初期値のリソースは_データベースの_1_ゾーンのほかは何も出ない() {
        let rules = all(r#"{"nodes":[
              {"id":"vpc-1","kind":"vpc","title":"","props":{}},
              {"id":"subnet-1","kind":"subnet","title":"","parent":"vpc-1","props":{}},
              {"id":"subnet-2","kind":"subnet","title":"","parent":"vpc-1","props":{}},
              {"id":"rds-1","kind":"rds","title":"","parent":"subnet-1","props":{}},
              {"id":"elasticache-1","kind":"elasticache","title":"","parent":"subnet-1","props":{}},
              {"id":"opensearch-1","kind":"opensearch","title":"","parent":"subnet-1","props":{}},
              {"id":"ec2-1","kind":"ec2","title":"","parent":"subnet-2","props":{}},
              {"id":"sqs-1","kind":"sqs","title":"","props":{}},
              {"id":"s3-1","kind":"s3","title":"","props":{}},
              {"id":"lambda-1","kind":"lambda","title":"","props":{}}
            ],"edges":[{"id":"e1","source":"lambda-1","target":"rds-1"}]}"#);
        assert_eq!(rules, ["rds-single-az"]);
    }

    #[test]
    fn 詳細設計で守りを外すと_危険になる() {
        let rules = all(r#"{"nodes":[
              {"id":"vpc-1","kind":"vpc","title":"","props":{}},
              {"id":"subnet-1","kind":"subnet","title":"","parent":"vpc-1","props":{}},
              {"id":"subnet-2","kind":"subnet","title":"","parent":"vpc-1","props":{}},
              {"id":"rds-1","kind":"rds","title":"","parent":"subnet-1","props":{"multiAz":true,
                "cfn":{"StorageEncrypted":false,"PubliclyAccessible":true}}},
              {"id":"ec2-1","kind":"ec2","title":"","parent":"subnet-2","props":{
                "cfn":{"MetadataOptions":{"HttpTokens":"optional"}}}},
              {"id":"sqs-1","kind":"sqs","title":"","props":{"cfn":{"SqsManagedSseEnabled":false}}},
              {"id":"s3-1","kind":"s3","title":"","props":{
                "cfn":{"PublicAccessBlockConfiguration":{"BlockPublicPolicy":false}}}},
              {"id":"lambda-1","kind":"lambda","title":"","props":{}}
            ],"edges":[]}"#);
        for want in [
            "rds-unencrypted",
            "rds-public",
            "ec2-imdsv1",
            "store-unencrypted",
            "s3-public-access",
        ] {
            assert!(rules.contains(&want), "{want} がない：{rules:?}");
        }
        assert!(!rules.contains(&"rds-single-az"));
    }

    #[test]
    fn 公開ブロックは_項目と詳細設計の両方で外しても_1_つだけ出る() {
        let rules = all(
            r#"{"nodes":[{"id":"s3-1","kind":"s3","title":"","props":{"block":false,
              "cfn":{"PublicAccessBlockConfiguration":{"BlockPublicAcls":false}}}}],"edges":[]}"#,
        );
        assert_eq!(rules, ["s3-public-access"]);
    }
}
