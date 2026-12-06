//! EFS（ファイルシステム、マウントターゲット、アクセスポイント）と、処理の部品からの線。

use engine::model::{Graph, Output};
use engine::{build, generate};
use serde_json::{Value, json};

fn load(name: &str) -> Graph {
    let path = format!("{}/tests/graphs/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// 変換して、参照・待ちあい・重複がないことも確かめる。
fn run(g: &Graph) -> Output {
    let built = build::build(g);
    assert_eq!(build::dangling(&built), Vec::<String>::new());
    assert_eq!(build::cycle(&built.resources), None);
    assert_eq!(build::duplicates(&built), Vec::<String>::new());
    generate(g)
}

fn draw(nodes: Value, edges: Value) -> Graph {
    serde_json::from_value(json!({"nodes": nodes, "edges": edges})).unwrap()
}

fn block(out: &Output, id: &str) -> String {
    let b = out.blocks.iter().find(|b| b.id == id);
    let b = b.unwrap_or_else(|| panic!("{id} がない"));
    let lines: Vec<&str> = out.code.lines().collect();
    lines[b.start..b.end].join("\n")
}

fn has(out: &Output, id: &str) -> bool {
    out.blocks.iter().any(|b| b.id == id)
}

fn count(out: &Output, typ: &str) -> usize {
    out.blocks.iter().filter(|b| b.typ == typ).count()
}

/// 部品・線 `id` についての、種類 `kind` のお知らせ。
fn notices<'a>(out: &'a Output, kind: &str, id: &str) -> Vec<&'a str> {
    let all = out.notices.iter().filter(|n| n.kind == kind);
    all.filter(|n| n.ids.iter().any(|i| i == id))
        .map(|n| n.text.as_str())
        .collect()
}

#[test]
fn サブネットに置くと_ファイルシステムと_マウントターゲットと_アクセスポイントが出る() {
    let out = run(&load("efs_alone"));
    let fs = block(&out, "FileSystem1");
    assert!(fs.contains("Type: AWS::EFS::FileSystem") && fs.contains("Encrypted: true"));
    let mount = block(&out, "FileSystem1MountTargetSubnet1");
    assert!(mount.contains("FileSystemId: !Ref FileSystem1"));
    assert!(mount.contains("SubnetId: !Ref Subnet1"));
    assert!(mount.contains("- !GetAtt FileSystem1SecurityGroup.GroupId"));
    assert!(block(&out, "FileSystem1SecurityGroup").contains("VpcId: !Ref Vpc1"));
    // root ではない利用者として、決まったフォルダだけを見せる
    let point = block(&out, "FileSystem1AccessPoint");
    assert!(point.contains("Uid: \"1000\"") && point.contains("Path: \"/data\""));
    assert!(!point.contains("Uid: \"0\""));
    // サブネットが 1 つなら、マウントターゲットも 1 つ。足したもののお知らせもない
    assert_eq!(count(&out, "AWS::EFS::MountTarget"), 1);
    assert!(notices(&out, "adjusted", "efs-1").is_empty());
}

#[test]
fn tls_を使わない接続は_ファイルシステムのポリシーで断る() {
    let out = run(&load("efs_alone"));
    let fs = block(&out, "FileSystem1");
    assert!(fs.contains("FileSystemPolicy:"));
    assert!(fs.contains("- Effect: Deny"));
    assert!(fs.contains("\"aws:SecureTransport\": \"false\""));
    // 許可は書かない（許すのは、線が相手のロールに足すポリシーだけ）
    assert!(!fs.contains("Effect: Allow"));
}

#[test]
fn 箱の外のファイルシステムは_コードに出さずに_置く場所を知らせる() {
    let mut g = load("efs_alone");
    let out = run(&g);
    assert!(!has(&out, "FileSystem2") && !has(&out, "FileSystem2AccessPoint"));
    let text = notices(&out, "pending", "efs-2");
    assert_eq!(text.len(), 1);
    assert!(text[0].contains("「箱の外」") && text[0].contains("サブネットの箱に置くと出ます"));
    g.lang = "en".into();
    assert!(notices(&run(&g), "pending", "efs-2")[0].contains("Place it in a subnet box"));
}

#[test]
fn 暗号化を切ると_そのとおりに出る() {
    let out = run(&load("efs_wired"));
    assert!(block(&out, "FileSystem1").contains("Encrypted: true"));
    assert!(block(&out, "FileSystem2").contains("Encrypted: false"));
    // 項目がなければ、暗号化する
    let g = draw(
        json!([
            {"id": "vpc-1", "kind": "vpc"},
            {"id": "subnet-1", "kind": "subnet", "parent": "vpc-1"},
            {"id": "efs-1", "kind": "efs", "parent": "subnet-1"}
        ]),
        json!([]),
    );
    assert!(block(&run(&g), "FileSystem1").contains("Encrypted: true"));
}

#[test]
fn マウントターゲットは_vpc_のゾーンごとに_1_つ置いて_足したことを知らせる() {
    let mut g = load("efs_wired");
    let out = run(&g);
    // 自分のサブネット（内部 A）と、もう 1 つのゾーンの同じ種類のサブネット（内部 B）。同じゾーンの公開 A には置かない
    assert!(has(&out, "FileSystem1MountTargetSubnet2"));
    assert!(has(&out, "FileSystem1MountTargetSubnet3"));
    assert!(!has(&out, "FileSystem1MountTargetSubnet1"));
    assert!(
        has(&out, "FileSystem2MountTargetSubnet3") && has(&out, "FileSystem2MountTargetSubnet2")
    );
    assert_eq!(count(&out, "AWS::EFS::MountTarget"), 4);
    let text = notices(&out, "adjusted", "efs-1");
    assert_eq!(text.len(), 1);
    assert!(text[0].contains("「内部 B」にも足しました"));
    g.lang = "en".into();
    assert!(notices(&run(&g), "adjusted", "efs-1")[0].contains("in \"内部 B\" as well"));
}

#[test]
fn 同じ種類のサブネットがないゾーンには_別の種類のサブネットに置く() {
    // プライベートが 1 つ（ゾーン 0）、パブリックが 2 つ（ゾーン 0 と 1）
    let g = draw(
        json!([
            {"id": "vpc-1", "kind": "vpc"},
            {"id": "subnet-1", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.0.0/24"}},
            {"id": "subnet-2", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.1.0/24", "scope": "パブリック"}},
            {"id": "subnet-3", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.2.0/24", "scope": "パブリック"}},
            {"id": "efs-1", "kind": "efs", "parent": "subnet-1"},
            {"id": "lambda-1", "kind": "lambda", "parent": "subnet-3"}
        ]),
        json!([{"id": "e1", "source": "lambda-1", "target": "efs-1"}]),
    );
    let out = run(&g);
    assert!(has(&out, "FileSystem1MountTargetSubnet1"));
    assert!(has(&out, "FileSystem1MountTargetSubnet3"));
    assert_eq!(count(&out, "AWS::EFS::MountTarget"), 2);
    // 関数は、自分のゾーンのマウントターゲットも待つ
    assert!(block(&out, "Function1").contains("      - FileSystem1MountTargetSubnet3\n"));
}

#[test]
fn 関数からの線は_2049_の穴と_マウントの権限と_マウントの設定を足す() {
    let out = run(&load("efs_wired"));
    let hole = block(&out, "Function1ToFileSystem1Ingress");
    assert!(hole.contains("GroupId: !GetAtt FileSystem1SecurityGroup.GroupId"));
    assert!(hole.contains("SourceSecurityGroupId: !GetAtt Function1SecurityGroup.GroupId"));
    assert!(hole.contains("FromPort: 2049") && hole.contains("ToPort: 2049"));
    let policy = block(&out, "Function1ToFileSystem1Policy");
    assert!(policy.contains("- !Ref Function1Role"));
    assert!(policy.contains("elasticfilesystem:ClientMount"));
    assert!(policy.contains("elasticfilesystem:ClientWrite"));
    assert!(policy.contains("Resource: !GetAtt FileSystem1.Arn"));
    // アクセスポイントを通したときだけ。root としての利用は許さない
    assert!(
        policy.contains("\"elasticfilesystem:AccessPointArn\": !GetAtt FileSystem1AccessPoint.Arn")
    );
    assert!(!out.code.contains("ClientRootAccess"));
    let f = block(&out, "Function1");
    assert!(f.contains(
        "FileSystemConfigs:\n        - Arn: !GetAtt FileSystem1AccessPoint.Arn\n          LocalMountPath: \"/mnt/filesystem1\""
    ));
    assert!(f.contains("\"/mnt/filesystem1\"") && f.contains("EFS_MOUNT_PATH"));
    // マウントターゲットとポリシーができてから作る
    assert!(f.contains(
        "DependsOn:\n      - FileSystem1MountTargetSubnet2\n      - FileSystem1MountTargetSubnet3\n      - Function1ToFileSystem1Policy\n"
    ));
    // マウントの設定は、線から来た部分として印が付く
    let b = out.blocks.iter().find(|b| b.id == "Function1").unwrap();
    assert!(
        out.marks
            .iter()
            .any(|m| m.owner == "e1" && m.start >= b.start && m.end <= b.end)
    );
}

#[test]
fn 読むだけの線には_書きこむ権限を付けない() {
    let out = run(&load("efs_wired"));
    let policy = block(&out, "Function2ToFileSystem1Policy");
    assert!(policy.contains("elasticfilesystem:ClientMount"));
    assert!(!policy.contains("elasticfilesystem:ClientWrite"));
    let p = out.permissions.iter().find(|p| p.edge == "e2").unwrap();
    assert_eq!((p.who.as_str(), p.what.as_str()), ("lambda-2", "efs-1"));
    assert_eq!(p.verbs, ["read"]);
    assert_eq!(p.actions, ["elasticfilesystem:ClientMount"]);
    // 書くだけの線でも、マウントの権限は要る
    let g = draw(
        json!([
            {"id": "vpc-1", "kind": "vpc"},
            {"id": "subnet-1", "kind": "subnet", "parent": "vpc-1"},
            {"id": "efs-1", "kind": "efs", "parent": "subnet-1"},
            {"id": "lambda-1", "kind": "lambda", "parent": "subnet-1"}
        ]),
        json!([{"id": "e1", "source": "lambda-1", "target": "efs-1", "access": "write"}]),
    );
    let policy = block(&run(&g), "Function1ToFileSystem1Policy");
    assert!(policy.contains("ClientMount") && policy.contains("ClientWrite"));
}

#[test]
fn 箱の外の関数からの線は_コードに出さずに_理由を知らせる() {
    let mut g = load("efs_wired");
    let out = run(&g);
    assert!(!has(&out, "Function3ToFileSystem1Ingress"));
    assert!(!has(&out, "Function3ToFileSystem1Policy"));
    let f = block(&out, "Function3");
    assert!(!f.contains("FileSystemConfigs") && !f.contains("EFS_MOUNT_PATH"));
    assert!(out.permissions.iter().all(|p| p.edge != "e3"));
    let text = notices(&out, "pending", "e3");
    assert_eq!(text.len(), 1);
    assert!(text[0].contains("「外」が VPC の外にあり"));
    g.lang = "en".into();
    assert!(notices(&run(&g), "pending", "e3")[0].contains("is outside the VPC"));
}

#[test]
fn 関数がマウントするのは_最初の_1_つだけで_2_つめはお知らせする() {
    let mut g = load("efs_wired");
    let out = run(&g);
    assert_eq!(
        block(&out, "Function1").matches("LocalMountPath").count(),
        1
    );
    assert!(!has(&out, "Function1ToFileSystem2Policy"));
    assert!(!has(&out, "Function1ToFileSystem2Ingress"));
    assert!(out.permissions.iter().all(|p| p.edge != "e4"));
    let text = notices(&out, "pending", "e4");
    assert_eq!(text.len(), 1);
    assert!(text[0].contains("「控え」") && text[0].contains("「共有」をマウントしています"));
    g.lang = "en".into();
    assert!(notices(&run(&g), "pending", "e4")[0].contains("can mount only one file system"));
}

#[test]
fn 別の_vpc_のファイルシステムは_1_つめに数えない() {
    // 1 本めは届かない（別の VPC）。2 本めを、マウントするファイルシステムにする
    let g = draw(
        json!([
            {"id": "vpc-1", "kind": "vpc"},
            {"id": "subnet-1", "kind": "subnet", "parent": "vpc-1"},
            {"id": "vpc-2", "kind": "vpc"},
            {"id": "subnet-2", "kind": "subnet", "parent": "vpc-2"},
            {"id": "efs-1", "kind": "efs", "parent": "subnet-2"},
            {"id": "efs-2", "kind": "efs", "parent": "subnet-1"},
            {"id": "lambda-1", "kind": "lambda", "parent": "subnet-1"}
        ]),
        json!([
            {"id": "e1", "source": "lambda-1", "target": "efs-1"},
            {"id": "e2", "source": "lambda-1", "target": "efs-2"}
        ]),
    );
    let out = run(&g);
    assert!(notices(&out, "pending", "e1")[0].contains("別々の VPC"));
    assert!(notices(&out, "pending", "e2").is_empty());
    assert!(block(&out, "Function1").contains("Arn: !GetAtt FileSystem2AccessPoint.Arn"));
}
