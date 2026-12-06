//! VPC の中の部品が使う、共通の道具。
//!
//! - `place`：部品が置かれたサブネットと VPC（論理 ID、パブリックか、外への出口）
//! - `spread`：2 つのアベイラビリティゾーンにまたがるサブネットの組
//! - `security_group`：部品 1 つに 1 つのセキュリティグループ（`{id}SecurityGroup`）
//! - `open`：線が、target のセキュリティグループに穴をあける（`{source}To{target}Ingress`）
//! - `open_from_outside`：箱に入らない部品（Firehose など）が、VPC の中の target へ届くための口
//! - `notice_*`：足りないときのお知らせの、共通の文
//!
//! どれも図だけを見て決まるので、`emits` の中からも使える。
//!
//! サブネットの決まり（`layout`）：
//! - アベイラビリティゾーンは図からは決まらない。VPC の中で、種類（パブリック／プライベート）ごとに、
//!   置いた順に `ZONES` 個へ振り分ける
//! - CIDR が VPC の範囲の外か、先に置いたサブネットと重なるときは、同じ大きさの空きへ移す
//!   （項目の初期値が同じなので、置いただけで重なる）。移したことは、VPC のお知らせに出る
//! - プライベートのサブネットの外への出口は、同じ VPC の NAT ゲートウェイ（同じゾーンのものを優先）

use std::fmt;

use crate::ir::{Group, Resource, Val, att, map, r, s};
use crate::model::Node;
use crate::wire::{Ctx, Out, Wire};

/// サブネットを振り分けるアベイラビリティゾーンの数。
/// 3 つめを使えないアカウントがあるリージョンでも通るように、2 つにしている。
pub const ZONES: usize = 2;

const VPC_CIDR: &str = "10.0.0.0/16";
const SUBNET_CIDR: &str = "10.0.0.0/24";

/// VPC とサブネットの大きさ（/16〜/28）。これより大きくても小さくても、作成に失敗する。
const SIZES: std::ops::RangeInclusive<u32> = 16..=28;

/// IPv4 の範囲。`base` は、範囲の先頭に直してある。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cidr {
    base: u32,
    len: u32,
}

fn mask(len: u32) -> u32 {
    if len == 0 { 0 } else { u32::MAX << (32 - len) }
}

/// 数字だけの欄（符号や、頭の 0 は受けつけない）。
fn digits(t: &str) -> Option<u32> {
    let plain = !t.is_empty() && t.len() <= 3 && t.chars().all(|c| c.is_ascii_digit());
    (plain && (t == "0" || !t.starts_with('0'))).then(|| t.parse().ok())?
}

impl Cidr {
    /// 読めたら、範囲と、「書いてあるアドレスが範囲の先頭だったか」を返す。
    fn parse(text: &str) -> Option<(Cidr, bool)> {
        let (addr, len) = text.trim().split_once('/')?;
        let len = digits(len).filter(|l| *l <= 32)?;
        let parts: Vec<&str> = addr.split('.').collect();
        if parts.len() != 4 {
            return None;
        }
        let mut raw = 0u32;
        for p in parts {
            raw = raw << 8 | digits(p).filter(|v| *v <= 255)?;
        }
        let base = raw & mask(len);
        Some((Cidr { base, len }, base == raw))
    }
    /// 範囲の終わり（含まない）。
    fn end(self) -> u64 {
        u64::from(self.base) + (1u64 << (32 - self.len))
    }
    fn overlaps(self, o: Cidr) -> bool {
        u64::from(self.base) < o.end() && u64::from(o.base) < self.end()
    }
    fn holds(self, o: Cidr) -> bool {
        o.len >= self.len && o.base & mask(self.len) == self.base
    }
    /// この範囲の中で、`taken` と重ならない、大きさ `len` の最初の空き。
    fn free(self, len: u32, taken: &[Cidr]) -> Option<Cidr> {
        if len < self.len {
            return None;
        }
        let step = 1u64 << (32 - len);
        let mut at = u64::from(self.base);
        while at < self.end() {
            let c = Cidr {
                base: at as u32,
                len,
            };
            match taken.iter().find(|t| t.overlaps(c)) {
                None => return Some(c),
                // ふさがっている範囲の終わりまで飛ばす
                Some(t) => at = t.end().div_ceil(step) * step,
            }
        }
        None
    }
}

impl fmt::Display for Cidr {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let b = self.base.to_be_bytes();
        write!(f, "{}.{}.{}.{}/{}", b[0], b[1], b[2], b[3], self.len)
    }
}

/// コードに出るサブネット。
pub(crate) struct Slot<'a> {
    pub node: &'a Node,
    pub cidr: Cidr,
    pub public: bool,
    /// 何番めのアベイラビリティゾーンか（0 始まり）。
    pub zone: usize,
}

/// サブネットがコードに出ない理由。
pub(crate) enum Lost {
    /// CIDR を読めない（項目に書いてあった文字）。
    Unreadable(String),
    /// VPC の範囲に、この大きさの空きがない（`/24` などの大きさ）。
    NoRoom(u32),
}

/// CIDR を書きかえた理由。
pub(crate) enum Why {
    /// 範囲の先頭のアドレスに直した。
    Tidied,
    /// VPC の範囲の外だった。
    Outside,
    /// このサブネット（部品の ID）と重なっていた。
    Overlap(String),
}

pub(crate) struct Change {
    pub node: String,
    pub from: String,
    pub to: Cidr,
    pub why: Why,
}

/// VPC の中の割りふり。
pub(crate) struct Layout<'a> {
    /// VPC の範囲。読めないときは `None`（VPC ごとコードに出ない）。
    pub range: Option<Cidr>,
    /// コードに出るサブネット（図の順）。
    pub slots: Vec<Slot<'a>>,
    pub lost: Vec<(&'a Node, Lost)>,
    pub changes: Vec<Change>,
    /// コードに出る NAT ゲートウェイ（パブリックのサブネットに置かれたもの）と、そのゾーン。
    pub nats: Vec<(&'a Node, usize)>,
}

impl<'a> Layout<'a> {
    pub fn slot(&self, subnet: &Node) -> Option<&Slot<'a>> {
        self.slots.iter().find(|s| s.node.id == subnet.id)
    }
    /// プライベートのサブネットの、外への出口になる NAT ゲートウェイ。同じゾーンのものが先、なければ最初のもの。
    pub fn nat_for(&self, slot: &Slot) -> Option<&'a Node> {
        if slot.public {
            return None;
        }
        let same = self.nats.iter().find(|(_, zone)| *zone == slot.zone);
        same.or(self.nats.first()).map(|(n, _)| *n)
    }
    /// この NAT ゲートウェイを出口にするサブネットがあるか。
    pub fn uses(&self, nat: &Node) -> bool {
        let mut via = self.slots.iter().filter_map(|s| self.nat_for(s));
        via.any(|n| n.id == nat.id)
    }
}

pub(crate) fn is_public(subnet: &Node) -> bool {
    subnet.text("scope") == Some("パブリック")
}

/// サブネットが入っている VPC（すぐ外側が VPC のときだけ）。
pub(crate) fn vpc_box<'a>(cx: &Ctx<'a>, subnet: &Node) -> Option<&'a Node> {
    cx.parent_of(subnet).filter(|p| p.kind == "vpc")
}

/// 部品が入っているサブネット（すぐ外側がサブネットのときだけ）。
pub(crate) fn subnet_box<'a>(cx: &Ctx<'a>, n: &Node) -> Option<&'a Node> {
    cx.parent_of(n).filter(|p| p.kind == "subnet")
}

pub(crate) fn layout<'a>(cx: &Ctx<'a>, vpc: &'a Node) -> Layout<'a> {
    let mut lay = Layout {
        range: None,
        slots: Vec::new(),
        lost: Vec::new(),
        changes: Vec::new(),
        nats: Vec::new(),
    };
    let text = vpc.text("cidr").unwrap_or(VPC_CIDR);
    let Some((range, tidy)) = Cidr::parse(text).filter(|(c, _)| SIZES.contains(&c.len)) else {
        return lay;
    };
    lay.range = Some(range);
    let change = |n: &Node, from: &str, to, why| Change {
        node: n.id.clone(),
        from: from.trim().to_string(),
        to,
        why,
    };
    if !tidy {
        lay.changes.push(change(vpc, text, range, Why::Tidied));
    }

    let subnets: Vec<&'a Node> = cx
        .children_of(vpc)
        .into_iter()
        .filter(|c| c.kind == "subnet")
        .collect();
    // 1 巡め：そのまま使える CIDR を、置いた順に確かめる
    let mut kept: Vec<(usize, Cidr)> = Vec::new();
    let mut moving: Vec<(usize, u32, Why)> = Vec::new();
    for (i, n) in subnets.iter().enumerate() {
        let text = n.text("cidr").unwrap_or(SUBNET_CIDR);
        let Some((c, tidy)) = Cidr::parse(text).filter(|(c, _)| SIZES.contains(&c.len)) else {
            lay.lost
                .push((n, Lost::Unreadable(text.trim().to_string())));
            continue;
        };
        if !range.holds(c) {
            moving.push((i, c.len, Why::Outside));
        } else if let Some((j, _)) = kept.iter().find(|(_, k)| k.overlaps(c)) {
            moving.push((i, c.len, Why::Overlap(subnets[*j].id.clone())));
        } else {
            if !tidy {
                lay.changes.push(change(n, text, c, Why::Tidied));
            }
            kept.push((i, c));
        }
    }
    // 2 巡め：使えなかったものを、空きへ移す
    for (i, len, why) in moving {
        let n = subnets[i];
        let taken: Vec<Cidr> = kept.iter().map(|(_, c)| *c).collect();
        match range.free(len, &taken) {
            Some(c) => {
                let text = n.text("cidr").unwrap_or(SUBNET_CIDR);
                lay.changes.push(change(n, text, c, why));
                kept.push((i, c));
            }
            None => lay.lost.push((n, Lost::NoRoom(len))),
        }
    }
    kept.sort_by_key(|(i, _)| *i);
    // ゾーンは、種類ごとに、置いた順に振り分ける。パブリックとプライベートの 1 つめが、同じゾーンに並ぶ
    let mut count = [0usize; 2];
    for (i, cidr) in kept {
        let node = subnets[i];
        let public = is_public(node);
        let zone = count[usize::from(public)] % ZONES;
        count[usize::from(public)] += 1;
        if public {
            let inside = cx.children_of(node).into_iter();
            lay.nats
                .extend(inside.filter(|c| c.kind == "natgw").map(|c| (c, zone)));
        }
        lay.slots.push(Slot {
            node,
            cidr,
            public,
            zone,
        });
    }
    lay
}

/// 部品が置かれた場所。
pub struct Place<'a> {
    pub subnet: &'a Node,
    pub vpc: &'a Node,
    /// サブネットの論理 ID（`!Ref` でサブネットの ID になる）。
    pub subnet_id: String,
    /// VPC の論理 ID。
    pub vpc_id: String,
    /// パブリックのサブネットか。
    pub public: bool,
    /// 何番めのアベイラビリティゾーンか（0 始まり）。
    pub zone: usize,
    /// プライベートのサブネットの、外への出口になる NAT ゲートウェイの論理 ID。
    pub nat: Option<String>,
}

fn place_in<'a>(cx: &Ctx<'a>, subnet: &'a Node) -> Option<Place<'a>> {
    let vpc = vpc_box(cx, subnet)?;
    let lay = layout(cx, vpc);
    let slot = lay.slot(subnet)?;
    Some(Place {
        subnet,
        vpc,
        subnet_id: cx.lid(&subnet.id).to_string(),
        vpc_id: cx.lid(&vpc.id).to_string(),
        public: slot.public,
        zone: slot.zone,
        nat: lay.nat_for(slot).map(|n| cx.lid(&n.id).to_string()),
    })
}

/// 部品 `n` が置かれたサブネットと VPC。コードに出るサブネットの、すぐ内側にあるときだけ `Some`。
/// VPC の中でしか動かない部品（rds など）は、`emits` でこれを確かめる。
pub fn place<'a>(cx: &Ctx<'a>, n: &Node) -> Option<Place<'a>> {
    place_in(cx, subnet_box(cx, n)?)
}

/// サブネット `subnet` そのものの場所。
pub(crate) fn place_of_subnet<'a>(cx: &Ctx<'a>, subnet: &'a Node) -> Option<Place<'a>> {
    place_in(cx, subnet)
}

/// 2 つのアベイラビリティゾーンにまたがるサブネットの論理 ID。ゾーンごとに 1 つで、先頭は `n` のサブネット。
/// ほかは、同じ VPC の同じ種類（パブリック／プライベート）のサブネットから、置いた順に選ぶ。
///
/// 返る数が `ZONES` より少なければ、図のサブネットが足りない。サブネットを勝手に増やすことはしないので、
/// 呼ぶ側は部品を出さずに、`notice_one_zone` で知らせる。
pub fn spread(cx: &Ctx, n: &Node) -> Vec<String> {
    let Some(here) = place(cx, n) else {
        return Vec::new();
    };
    let lay = layout(cx, here.vpc);
    let mut zones = vec![here.zone];
    let mut ids = vec![here.subnet_id];
    for slot in &lay.slots {
        if slot.public == here.public && !zones.contains(&slot.zone) {
            zones.push(slot.zone);
            ids.push(cx.lid(&slot.node.id).to_string());
        }
    }
    ids
}

/// 部品のセキュリティグループの論理 ID（`{id}SecurityGroup`）。
pub fn security_group_id(cx: &Ctx, n: &Node) -> String {
    format!("{}SecurityGroup", cx.lid(&n.id))
}

/// 部品のセキュリティグループを出す。外向きは既定（すべて許可）、内向きは空。内向きは、線が `open` で足す。
/// 返すのはグループの ID（`!GetAtt {id}SecurityGroup.GroupId`）。サブネットに置かれていなければ、何も出さず `None`。
///
/// サブネットに置かれた部品は、`emit` で必ずこれを 1 回呼ぶ（`open` が、両端のグループを指すため）。
pub fn security_group(cx: &Ctx, n: &Node, out: &mut Out) -> Option<Val> {
    let here = place(cx, n)?;
    let (id, title) = (security_group_id(cx, n), cx.title(&n.id));
    let comment = if cx.en {
        format!("Security group for {title}")
    } else {
        format!("{title} のセキュリティグループ")
    };
    // 説明に書けるのは英数字と一部の記号だけ。あとから変えると作り直しになるので、言葉によらず同じにする
    let props = map(vec![
        (
            "GroupDescription",
            s(&format!("Access to {}", cx.lid(&n.id))),
        ),
        ("VpcId", r(&here.vpc_id)),
    ]);
    let res = Resource::new(
        &id,
        "AWS::EC2::SecurityGroup",
        Group::Permission,
        &n.id,
        &comment,
        props,
    );
    out.add(res);
    Some(att(&id, "GroupId"))
}

/// 線が届かない理由。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Blocked {
    /// source が VPC の中（コードに出るサブネット）にない。
    SourceOutside,
    /// target が VPC の中にない。
    TargetOutside,
    /// source と target が、別の VPC にある。
    OtherVpc,
}

/// 線 `w` の source から target へ、TCP の `port` で届くようにする。
/// target のセキュリティグループに、source のグループからの内向きを足す（`{source}To{target}Ingress`）。
/// グループの本体にお互いを書かないので、待ちあいにならない。
///
/// 届かない組み合わせでは何も出さず、理由を返す。呼ぶ側は、線のほかのもの（ポリシー、環境変数）も出さずに、
/// `notice_blocked` で知らせる。
pub fn open(cx: &Ctx, w: &Wire, out: &mut Out, port: i64) -> Result<String, Blocked> {
    let to = place(cx, w.dst).ok_or(Blocked::TargetOutside)?;
    let from = place(cx, w.src).ok_or(Blocked::SourceOutside)?;
    if from.vpc.id != to.vpc.id {
        return Err(Blocked::OtherVpc);
    }
    let props = map(vec![
        ("GroupId", att(&security_group_id(cx, w.dst), "GroupId")),
        (
            "SourceSecurityGroupId",
            att(&security_group_id(cx, w.src), "GroupId"),
        ),
        ("IpProtocol", s("tcp")),
        ("FromPort", Val::Num(port)),
        ("ToPort", Val::Num(port)),
        ("Description", s(&format!("{} to {}", w.a, w.z))),
    ]);
    let res = w.resource(
        "Ingress",
        "AWS::EC2::SecurityGroupIngress",
        Group::Permission,
        props,
    );
    let id = res.id.clone();
    out.add(res);
    Ok(id)
}

/// 箱に入らない部品が、VPC の中へ届くための口。
pub struct Door {
    /// 線のためのセキュリティグループの論理 ID（`{source}To{target}SecurityGroup`）。source が作るネットワークの口に付ける。
    pub group_id: String,
    /// target のグループにあけた穴の論理 ID（`{source}To{target}Ingress`）。
    pub ingress_id: String,
    /// target の場所。source がネットワークの口を作るサブネットを選ぶのに使う。
    pub vpc_id: String,
}

/// 箱に入らない部品（Firehose など。自分のセキュリティグループを持たない）が source の線 `w` で、
/// VPC の中の target へ、TCP の `port` で届くようにする。
/// 線ごとのセキュリティグループを target の VPC に作り、target のグループに、そこからの内向きを足す。
/// source は、自分が VPC の中に作るネットワークの口（ENI）に、返ってきたグループを付ける。
///
/// target がサブネットに置かれていなければ、何も出さず、理由を返す。
pub fn open_from_outside(cx: &Ctx, w: &Wire, out: &mut Out, port: i64) -> Result<Door, Blocked> {
    let to = place(cx, w.dst).ok_or(Blocked::TargetOutside)?;
    let note = format!("{} to {}", w.a, w.z);
    let group = w.resource(
        "SecurityGroup",
        "AWS::EC2::SecurityGroup",
        Group::Permission,
        map(vec![
            ("GroupDescription", s(&note)),
            ("VpcId", r(&to.vpc_id)),
        ]),
    );
    let group_id = group.id.clone();
    out.add(group);
    let props = map(vec![
        ("GroupId", att(&security_group_id(cx, w.dst), "GroupId")),
        ("SourceSecurityGroupId", att(&group_id, "GroupId")),
        ("IpProtocol", s("tcp")),
        ("FromPort", Val::Num(port)),
        ("ToPort", Val::Num(port)),
        ("Description", s(&note)),
    ]);
    let ingress = w.resource(
        "Ingress",
        "AWS::EC2::SecurityGroupIngress",
        Group::Permission,
        props,
    );
    let ingress_id = ingress.id.clone();
    out.add(ingress);
    Ok(Door {
        group_id,
        ingress_id,
        vpc_id: to.vpc_id,
    })
}

/// 「この線は届かないので、コードに出していない」のお知らせ。
pub fn notice_blocked(cx: &Ctx, w: &Wire, out: &mut Out, why: Blocked) {
    let (a, z) = (cx.title(&w.src.id), cx.title(&w.dst.id));
    let text = match (why, cx.en) {
        (Blocked::SourceOutside, false) => format!(
            "「{a}」から「{z}」への線は、コードに出していません。「{a}」が VPC の外にあり、VPC の中の「{z}」には届かないためです。「{a}」を、「{z}」と同じ VPC のサブネットの中に置いてください。"
        ),
        (Blocked::SourceOutside, true) => format!(
            "The line from \"{a}\" to \"{z}\" is not in the code. \"{a}\" is outside the VPC and cannot reach \"{z}\" inside it. Place \"{a}\" in a subnet of the same VPC as \"{z}\"."
        ),
        (Blocked::TargetOutside, false) => format!(
            "「{a}」から「{z}」への線は、コードに出していません。「{z}」が VPC の中にないためです。「{z}」を、「{a}」と同じ VPC のサブネットの中に置いてください。"
        ),
        (Blocked::TargetOutside, true) => format!(
            "The line from \"{a}\" to \"{z}\" is not in the code, because \"{z}\" is not inside a VPC. Place \"{z}\" in a subnet of the same VPC as \"{a}\"."
        ),
        (Blocked::OtherVpc, false) => format!(
            "「{a}」から「{z}」への線は、コードに出していません。別々の VPC にあり、そのままでは届かないためです。同じ VPC のサブネットの中に置いてください。"
        ),
        (Blocked::OtherVpc, true) => format!(
            "The line from \"{a}\" to \"{z}\" is not in the code. They are in different VPCs and cannot reach each other as they are. Place both in subnets of the same VPC."
        ),
    };
    out.notice("pending", text, vec![w.edge.id.clone()]);
}

/// 「サブネットの中に置くと出る（つながる）」のお知らせ。サブネットに置かれていない部品が `emit` で呼ぶ。
///
/// 置かれていれば何も出さない。箱の外でも動く部品（lambda など、`emits` が `true` のもの）は、
/// 箱の外にあるときも何も出さない。入っているサブネットがコードに出ないときは、
/// サブネット（か VPC）の側のお知らせに、この部品と線が入っているので、ここでは出さない。
pub fn notice_unplaced(cx: &Ctx, n: &Node, out: &mut Out) {
    if subnet_box(cx, n).is_some() {
        return;
    }
    let (title, works) = (cx.title(&n.id), cx.emits(n));
    let text = match (works, n.parent.is_some(), cx.en) {
        (true, false, _) => return,
        (true, true, false) => format!(
            "「{title}」は、VPC につないでいません。サブネットの中に置かれていないためです。サブネットの箱の中に置くと、つながります。"
        ),
        (true, true, true) => format!(
            "\"{title}\" is not connected to the VPC, because it is not inside a subnet. Place it in a subnet box to connect it."
        ),
        (false, _, false) => format!(
            "「{title}」は、コードに出していません。VPC の中でしか動かない部品のためです。VPC の中の、サブネットの箱に置くと出ます。"
        ),
        (false, _, true) => format!(
            "\"{title}\" is not in the code, because it only runs inside a VPC. Place it in a subnet box inside a VPC."
        ),
    };
    let mut ids = vec![n.id.clone()];
    if !works {
        ids.extend(cx.line_ids(n));
    }
    out.notice("pending", text, ids);
}

/// 「同じ VPC にサブネットをもう 1 つ置くと出る」のお知らせ。`spread` の結果が足りない部品が `emit` で呼ぶ。
pub fn notice_one_zone(cx: &Ctx, n: &Node, out: &mut Out) {
    let Some(here) = place(cx, n) else {
        return;
    };
    let (title, vpc) = (cx.title(&n.id), cx.title(&here.vpc.id));
    let text = match (cx.en, here.public) {
        (false, public) => format!(
            "「{title}」は、コードに出していません。2 つのアベイラビリティゾーンのサブネットが要るためです。「{vpc}」に、{}のサブネットをもう 1 つ置くと出ます。",
            if public {
                "パブリック"
            } else {
                "プライベート"
            }
        ),
        (true, public) => format!(
            "\"{title}\" is not in the code, because it needs subnets in two Availability Zones. Place one more {} subnet in \"{vpc}\".",
            if public { "public" } else { "private" }
        ),
    };
    let mut ids = vec![n.id.clone()];
    ids.extend(cx.line_ids(n));
    out.notice("pending", text, ids);
}

/// サブネットに置かれた処理の部品 `n` から、VPC の外のサービス（DynamoDB、S3 など）と外部へ出る線があるのに、
/// 外への出口がないときのお知らせ。処理の部品が `emit` で呼ぶ。NAT ゲートウェイを勝手に足すことはしない。
///
/// `public_ip` は、パブリックのサブネットに置かれたとき、その部品が公開の IP アドレスを持つか
/// （関数は持てない。コンテナやサーバーは、設定で持てる）。
pub fn notice_no_way_out(cx: &Ctx, n: &Node, out: &mut Out, public_ip: bool) {
    let Some(here) = place(cx, n) else {
        return;
    };
    if here.nat.is_some() || (here.public && public_ip) {
        return;
    }
    // VPC の中を通って届く相手（サブネットに置かれた DB など）は、`open` が扱う。
    // それ以外の相手は、AWS の公開の入口（API）へ出ていく。関数の呼び出しも、相手がどこにあっても API を通る
    let mut ids = vec![n.id.clone()];
    let mut names = Vec::new();
    let mut seen = Vec::new();
    for e in cx.edges().iter().filter(|e| e.source == n.id) {
        let Some(to) = cx.node(&e.target) else {
            continue;
        };
        let outside = to.kind == "external"
            || (cx.emits(to) && (to.kind == "lambda" || place(cx, to).is_none()));
        if !outside {
            continue;
        }
        ids.push(e.id.clone());
        if !seen.contains(&&e.target) {
            seen.push(&e.target);
            names.push(cx.title(&to.id));
        }
    }
    if names.is_empty() {
        return;
    }
    let title = cx.title(&n.id);
    let text = if cx.en {
        let names: Vec<String> = names.iter().map(|t| format!("\"{t}\"")).collect();
        let names = names.join(", ");
        if here.public {
            format!(
                "\"{title}\" cannot reach {names}. Those are reached by going out of the VPC, and \"{title}\" is in a public subnet without a public IP address of its own. Move it to a private subnet in a VPC that has a NAT gateway, or set up VPC endpoints."
            )
        } else {
            format!(
                "\"{title}\" cannot reach {names}. Those are reached by going out of the VPC, and \"{title}\" is in a private subnet of a VPC with no NAT gateway. Place a NAT gateway in a public subnet, or set up VPC endpoints."
            )
        }
    } else {
        let names: Vec<String> = names.iter().map(|t| format!("「{t}」")).collect();
        let names = names.join("");
        if here.public {
            format!(
                "「{title}」から{names}には届きません。どれも VPC の外を通る相手ですが、「{title}」はパブリックのサブネットにあっても、公開の IP アドレスが付かないためです。NAT ゲートウェイのある VPC の、プライベートのサブネットに移すか、VPC エンドポイントを用意してください。"
            )
        } else {
            format!(
                "「{title}」から{names}には届きません。どれも VPC の外を通る相手ですが、「{title}」はプライベートのサブネットにあり、VPC に NAT ゲートウェイがないためです。パブリックのサブネットに NAT ゲートウェイを置くか、VPC エンドポイントを用意してください。"
            )
        }
    };
    out.notice("pending", text, ids);
}

/// 箱の中のすべての部品（箱の中の箱の中も）。
pub(crate) fn inside<'a>(cx: &Ctx<'a>, boxed: &Node) -> Vec<&'a Node> {
    let mut found: Vec<&'a Node> = Vec::new();
    let mut next = cx.children_of(boxed);
    // 入力が壊れていて親が輪になっていても、止まるようにする
    while let Some(n) = next.pop() {
        if found.iter().any(|f| f.id == n.id) || n.id == boxed.id {
            continue;
        }
        next.extend(cx.children_of(n));
        found.push(n);
    }
    found
}

/// 箱がコードに出ないときの「関係するもの」：箱、中の部品、それらにつながる線。
pub(crate) fn ids_inside(cx: &Ctx, boxed: &Node) -> Vec<String> {
    let mut ids = vec![boxed.id.clone()];
    let all = inside(cx, boxed);
    // 図の順にそろえる
    let all = cx
        .nodes()
        .iter()
        .filter(|n| all.iter().any(|a| a.id == n.id));
    let all: Vec<&Node> = all.collect();
    ids.extend(all.iter().map(|n| n.id.clone()));
    for n in all {
        for line in cx.line_ids(n) {
            if !ids.contains(&line) {
                ids.push(line);
            }
        }
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Graph;

    /// VPC が 2 つ。`vpc-1` にはプライベートのサブネットが 2 つとパブリックが 1 つ、`vpc-2` にはプライベートが 1 つ。
    /// 関数は、`lambda-1`・`lambda-2` が `vpc-1` の別々のサブネット、`lambda-3` が `vpc-2`、`lambda-4` が箱の外。
    fn graph(lang: &str) -> Graph {
        let text = r#"{"nodes": [
            {"id": "vpc-1", "kind": "vpc", "title": "VPC"},
            {"id": "subnet-1", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.0.0/24"}},
            {"id": "subnet-2", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.1.0/24"}},
            {"id": "subnet-3", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.2.0/24", "scope": "パブリック"}},
            {"id": "vpc-2", "kind": "vpc", "title": "別の VPC"},
            {"id": "subnet-4", "kind": "subnet", "parent": "vpc-2"},
            {"id": "lambda-1", "kind": "lambda", "title": "注文", "parent": "subnet-1"},
            {"id": "lambda-2", "kind": "lambda", "title": "集計", "parent": "subnet-2"},
            {"id": "lambda-3", "kind": "lambda", "title": "別", "parent": "subnet-4"},
            {"id": "lambda-4", "kind": "lambda", "title": "外"},
            {"id": "lambda-5", "kind": "lambda", "title": "公開", "parent": "subnet-3"}
        ], "edges": [
            {"id": "e1", "source": "lambda-1", "target": "lambda-2"},
            {"id": "e2", "source": "lambda-4", "target": "lambda-2"},
            {"id": "e3", "source": "lambda-3", "target": "lambda-2"},
            {"id": "e4", "source": "lambda-1", "target": "lambda-4"}
        ]}"#;
        let mut g: Graph = serde_json::from_str(text).unwrap();
        g.lang = lang.into();
        g
    }

    fn wire<'a>(cx: &Ctx<'a>, edge: &str) -> Wire<'a> {
        let e = cx.edges().iter().find(|e| e.id == edge).unwrap();
        Wire::new(cx, e, false)
    }

    #[test]
    fn 置かれた場所から_サブネットと_vpc_の論理_id_を引く() {
        let g = graph("ja");
        let cx = Ctx::new(&g);
        let here = place(&cx, cx.node("lambda-2").unwrap()).unwrap();
        assert_eq!(
            (here.subnet_id.as_str(), here.vpc_id.as_str()),
            ("Subnet2", "Vpc1")
        );
        assert!(!here.public && here.zone == 1 && here.nat.is_none());
        let here = place(&cx, cx.node("lambda-5").unwrap()).unwrap();
        assert!(here.public && here.zone == 0);
        assert!(place(&cx, cx.node("lambda-4").unwrap()).is_none());
    }

    #[test]
    fn 同じ種類のサブネットを_ゾーンごとに_1_つずつ集める() {
        let g = graph("ja");
        let cx = Ctx::new(&g);
        let of = |id: &str| spread(&cx, cx.node(id).unwrap());
        // 自分のサブネットが先頭
        assert_eq!(of("lambda-1"), ["Subnet1", "Subnet2"]);
        assert_eq!(of("lambda-2"), ["Subnet2", "Subnet1"]);
        // パブリックは 1 つ、別の VPC もプライベートが 1 つだけ：足りない
        assert_eq!(of("lambda-5"), ["Subnet3"]);
        assert_eq!(of("lambda-3"), ["Subnet4"]);
        assert!(of("lambda-4").is_empty());

        let mut out = Out::default();
        notice_one_zone(&cx, cx.node("lambda-5").unwrap(), &mut out);
        let n = &out.notices[0];
        assert_eq!(n.kind, "pending");
        assert!(
            n.text
                .contains("「VPC」に、パブリックのサブネットをもう 1 つ")
        );
        assert_eq!(n.ids[0], "lambda-5");
    }

    #[test]
    fn 線は_target_のグループに_source_のグループからの内向きを足す() {
        let g = graph("ja");
        let cx = Ctx::new(&g);
        let mut out = Out::default();
        let sg = security_group(&cx, cx.node("lambda-2").unwrap(), &mut out);
        assert_eq!(sg, Some(att("Function2SecurityGroup", "GroupId")));
        assert!(security_group(&cx, cx.node("lambda-4").unwrap(), &mut out).is_none());

        let id = open(&cx, &wire(&cx, "e1"), &mut out, 5432).unwrap();
        assert_eq!(id, "Function1ToFunction2Ingress");
        let res = out.resources.iter().find(|r| r.id == id).unwrap();
        assert_eq!(
            (res.typ, res.owners.as_slice()),
            ("AWS::EC2::SecurityGroupIngress", &["e1".to_string()][..])
        );
        // 両端のグループを指すのは、この別のリソースだけ（グループどうしは待ちあわない）
        assert_eq!(
            res.deps(),
            ["Function2SecurityGroup", "Function1SecurityGroup"]
        );
        let group = out
            .resources
            .iter()
            .find(|r| r.id == "Function2SecurityGroup")
            .unwrap();
        assert_eq!(group.deps(), ["Vpc1"]);
    }

    #[test]
    fn 届かない線は_理由を返し_何も出さない() {
        for (lang, word) in [
            ("ja", "コードに出していません"),
            ("en", "is not in the code"),
        ] {
            let g = graph(lang);
            let cx = Ctx::new(&g);
            let mut out = Out::default();
            let cases = [
                ("e2", Blocked::SourceOutside),
                ("e3", Blocked::OtherVpc),
                ("e4", Blocked::TargetOutside),
            ];
            for (edge, why) in cases {
                let w = wire(&cx, edge);
                assert_eq!(open(&cx, &w, &mut out, 5432), Err(why));
                notice_blocked(&cx, &w, &mut out, why);
                let n = out.notices.last().unwrap();
                assert!(n.kind == "pending" && n.text.contains(word) && n.ids == [edge]);
            }
            assert!(out.resources.is_empty());
        }
    }

    #[test]
    fn 箱に入らない部品には_線ごとのグループを作って_そこからだけ通す() {
        let g = graph("ja");
        let cx = Ctx::new(&g);
        let mut out = Out::default();
        // 箱の外の関数（lambda-4）を、箱に入らない部品に見立てる
        let door = open_from_outside(&cx, &wire(&cx, "e2"), &mut out, 443).unwrap();
        assert_eq!(
            (
                door.group_id.as_str(),
                door.ingress_id.as_str(),
                door.vpc_id.as_str()
            ),
            (
                "Function4ToFunction2SecurityGroup",
                "Function4ToFunction2Ingress",
                "Vpc1"
            )
        );
        let group = &out.resources[0];
        assert_eq!(
            (group.typ, group.deps()),
            ("AWS::EC2::SecurityGroup", vec!["Vpc1".to_string()])
        );
        assert_eq!(
            out.resources[1].deps(),
            [
                "Function2SecurityGroup",
                "Function4ToFunction2SecurityGroup"
            ]
        );
        // target が箱の外なら、何も出さない
        let mut out = Out::default();
        let blocked = open_from_outside(&cx, &wire(&cx, "e4"), &mut out, 443);
        assert!(matches!(blocked, Err(Blocked::TargetOutside)) && out.resources.is_empty());
    }

    fn cidr(text: &str) -> Cidr {
        Cidr::parse(text).unwrap().0
    }

    #[test]
    fn cidr_は_決まった書き方だけを読む() {
        assert_eq!(cidr("10.0.0.0/16").to_string(), "10.0.0.0/16");
        assert_eq!(cidr(" 192.168.1.0/24 ").to_string(), "192.168.1.0/24");
        // 範囲の先頭でないアドレスは、先頭に直す
        assert_eq!(
            Cidr::parse("10.0.1.7/24"),
            Some((cidr("10.0.1.0/24"), false))
        );
        for bad in [
            "",
            "10.0.0.0",
            "10.0.0/16",
            "10.0.0.0/33",
            "10.0.0.256/24",
            "10.0.0.0/+8",
            "010.0.0.0/8",
            "a.b.c.d/8",
        ] {
            assert_eq!(Cidr::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn 範囲の重なりと_空きを見つける() {
        let vpc = cidr("10.0.0.0/16");
        assert!(vpc.holds(cidr("10.0.255.0/24")) && !vpc.holds(cidr("10.1.0.0/24")));
        assert!(!cidr("10.0.0.0/24").holds(vpc));
        assert!(cidr("10.0.0.0/24").overlaps(cidr("10.0.0.128/25")));
        assert!(!cidr("10.0.0.0/24").overlaps(cidr("10.0.1.0/24")));
        let taken = [cidr("10.0.0.0/24"), cidr("10.0.1.0/25")];
        assert_eq!(vpc.free(24, &taken), Some(cidr("10.0.2.0/24")));
        assert_eq!(vpc.free(26, &taken), Some(cidr("10.0.1.128/26")));
        assert_eq!(vpc.free(17, &taken), Some(cidr("10.0.128.0/17")));
        assert_eq!(vpc.free(16, &taken), None);
        assert_eq!(vpc.free(8, &[]), None);
        // 範囲の終わりが 32 ビットの端でも、止まる
        let top = cidr("255.255.255.0/24");
        assert_eq!(top.free(25, &[cidr("255.255.255.0/24")]), None);
    }
}
