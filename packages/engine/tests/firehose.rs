use engine::model::Graph;
use engine::{build, generate};

fn load(name: &str) -> Graph {
    let path = format!("{}/tests/graphs/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn block(out: &engine::model::Output, id: &str) -> String {
    let lines: Vec<&str> = out.code.lines().collect();
    let b = out.blocks.iter().find(|b| b.id == id).unwrap();
    lines[b.start..b.end].join("\n")
}

#[test]
fn 配信先がないあいだは_コードに出さずに_つなぐものを知らせる() {
    let out = generate(&load("firehose_alone"));
    // 配信ストリームも、そこを指す権限・環境変数も出ない
    assert!(!out.code.contains("DeliveryStream1"));
    assert!(!out.code.contains("DELIVERY_STREAM_NAME"));
    assert!(out.permissions.is_empty());
    let n = out
        .notices
        .iter()
        .find(|n| n.ids[0] == "firehose-1")
        .unwrap();
    assert_eq!(n.kind, "pending");
    // 部品と、出なかった線（箱の外にあってコードに出ない OpenSearch への e3 も入る）
    assert_eq!(n.ids, ["firehose-1", "e1", "e2", "e3"]);
    assert!(n.text.contains("S3 につなぐと出ます"));
    let mut en = load("firehose_alone");
    en.lang = "en".into();
    let out = generate(&en);
    assert!(
        out.notices
            .iter()
            .any(|n| n.ids[0] == "firehose-1" && n.text.contains("Connect it to S3"))
    );
}

#[test]
fn バケットにつなぐと_配信ストリームとロールが出る() {
    let g = load("firehose_wired");
    let out = generate(&g);
    let stream = block(&out, "DeliveryStream1");
    assert!(stream.contains("DeliveryStreamType: DirectPut"));
    assert!(stream.contains("KeyType: AWS_OWNED_CMK"));
    assert!(stream.contains("BucketARN: !GetAtt Bucket1.Arn"));
    assert!(stream.contains("RoleARN: !GetAtt DeliveryStream1Role.Arn"));
    assert!(stream.contains("IntervalInSeconds: 60"));
    // 権限が付いてから作る
    assert!(stream.contains("- DeliveryStream1ToBucket1Policy"));
    let role = block(&out, "DeliveryStream1Role");
    assert!(role.contains("Service: firehose.amazonaws.com"));
    assert!(role.contains("aws:SourceAccount"));
    let p = out.permissions.iter().find(|p| p.edge == "e2").unwrap();
    assert_eq!((p.who.as_str(), p.what.as_str()), ("firehose-1", "s3-1"));
    assert_eq!(p.verbs, ["write"]);
    assert!(p.actions.iter().all(|a| !a.contains("Delete")));
    assert_eq!(build::cycle(&build::build(&g).resources), None);
}

#[test]
fn 処理の部品から配信ストリームへの線は_送る権限と名前になる() {
    let out = generate(&load("firehose_wired"));
    let p = out.permissions.iter().find(|p| p.edge == "e1").unwrap();
    assert_eq!(p.verbs, ["send"]);
    assert_eq!(p.actions, ["firehose:PutRecord", "firehose:PutRecordBatch"]);
    let policy = block(&out, "Function1ToDeliveryStream1Policy");
    assert!(policy.contains("Resource: !GetAtt DeliveryStream1.Arn"));
    assert!(
        out.code
            .contains("DELIVERY_STREAM_NAME: !Ref DeliveryStream1")
    );
}

#[test]
fn 配信先は_1_つだけで_2_つめはお知らせする() {
    let out = generate(&load("firehose_wired"));
    assert!(!out.code.contains("DeliveryStream1ToBucket2Policy"));
    assert!(out.permissions.iter().all(|p| p.edge != "e3"));
    let n = out.notices.iter().find(|n| n.ids == ["e3"]).unwrap();
    assert_eq!(n.kind, "pending");
    assert!(n.text.contains("「控え」") && n.text.contains("「保管」"));
    // コードに出ない相手（箱の外の OpenSearch）への線は、その部品のお知らせに任せる
    assert!(out.notices.iter().all(|n| n.ids != ["e4"]));
}

#[test]
fn ストリームからつなぐと_入力元が_kinesis_になる() {
    let g = load("firehose_kinesis");
    let out = generate(&g);
    let stream = block(&out, "DeliveryStream1");
    assert!(stream.contains("DeliveryStreamType: KinesisStreamAsSource"));
    assert!(stream.contains("KinesisStreamARN: !GetAtt Stream1.Arn"));
    // 入力元が Kinesis のときは、配信ストリームの側の暗号化を指定できない
    assert!(!stream.contains("DeliveryStreamEncryptionConfigurationInput"));
    assert!(stream.contains("- Stream1ToDeliveryStream1Policy"));
    let p = out.permissions.iter().find(|p| p.edge == "e2").unwrap();
    assert_eq!(
        (p.who.as_str(), p.what.as_str()),
        ("firehose-1", "kinesis-1")
    );
    assert_eq!(p.verbs, ["stream"]);
    assert!(block(&out, "Stream1ToDeliveryStream1Policy").contains("- !Ref DeliveryStream1Role"));
    assert_eq!(build::cycle(&build::build(&g).resources), None);
}

#[test]
fn 入力元が_kinesis_のとき_ほかから送る線は出さずにお知らせする() {
    let out = generate(&load("firehose_kinesis"));
    assert!(!out.code.contains("firehose:PutRecord"));
    assert!(!out.code.contains("DELIVERY_STREAM_NAME"));
    assert!(!out.code.contains("Stream2ToDeliveryStream1Policy"));
    assert!(
        out.permissions
            .iter()
            .all(|p| p.edge != "e4" && p.edge != "e5")
    );
    for (edge, from) in [("e4", "「受付」"), ("e5", "「予備」")] {
        let n = out.notices.iter().find(|n| n.ids == [edge]).unwrap();
        assert_eq!(n.kind, "pending");
        assert!(n.text.contains(from) && n.text.contains("「クリック」"));
    }
    let mut en = load("firehose_kinesis");
    en.lang = "en".into();
    let out = generate(&en);
    assert!(
        out.notices
            .iter()
            .any(|n| n.ids == ["e4"] && n.text.contains("reads from Kinesis"))
    );
}

#[test]
fn opensearch_にもつなぐと_ドメインへ配信して_同じレコードを_s3_にも残す() {
    let g = load("firehose_opensearch");
    let out = generate(&g);
    let stream = block(&out, "DeliveryStream1");
    assert!(!stream.contains("ExtendedS3DestinationConfiguration"));
    assert!(stream.contains("AmazonopensearchserviceDestinationConfiguration:"));
    assert!(stream.contains("DomainARN: !GetAtt SearchDomain1.Arn"));
    assert!(stream.contains("IndexName: deliverystream1"));
    assert!(stream.contains("IntervalInSeconds: 60"));
    // S3 への線も引いてあるので、すべてのレコードが S3 にも入る（S3 がないと作れない）
    assert!(stream.contains("S3BackupMode: AllDocuments"));
    assert!(stream.contains("S3Configuration:\n          BucketARN: !GetAtt Bucket1.Arn"));
    // 権限と、セキュリティグループの穴ができてから作る
    for id in [
        "DeliveryStream1ToBucket1Policy",
        "DeliveryStream1ToSearchDomain1Policy",
        "DeliveryStream1ToSearchDomain1Ingress",
    ] {
        assert!(stream.contains(&format!("      - {id}\n")), "{id}");
    }
    let built = build::build(&g);
    assert_eq!(build::cycle(&built.resources), None);
    assert_eq!(build::dangling(&built), Vec::<String>::new());
    assert_eq!(build::duplicates(&built), Vec::<String>::new());
    let n = out.notices.iter().find(|n| n.ids == ["firehose-1", "e2"]);
    let n = n.unwrap();
    assert_eq!(n.kind, "adjusted");
    assert!(n.text.contains("「deliverystream1」") && n.text.contains("「保管」にも残します"));
    assert!(
        n.text
            .contains("DeliveryStream1ToSearchDomain1SecurityGroup")
    );
}

#[test]
fn vpc_の中のドメインへは_firehose_用のセキュリティグループを通して届ける() {
    let out = generate(&load("firehose_opensearch"));
    let stream = block(&out, "DeliveryStream1");
    // ドメインと同じサブネットに、Firehose のロールでネットワークの口を作る
    assert!(stream.contains(
        "VpcConfiguration:\n          RoleARN: !GetAtt DeliveryStream1Role.Arn\n          SubnetIds:\n            - !Ref Subnet1\n            - !Ref Subnet2\n          SecurityGroupIds:\n            - !GetAtt DeliveryStream1ToSearchDomain1SecurityGroup.GroupId"
    ));
    let group = block(&out, "DeliveryStream1ToSearchDomain1SecurityGroup");
    assert!(group.contains("VpcId: !Ref Vpc1") && !group.contains("SecurityGroupIngress"));
    // ドメインの 443 を、Firehose のグループからだけあける
    let hole = block(&out, "DeliveryStream1ToSearchDomain1Ingress");
    assert!(hole.contains("GroupId: !GetAtt SearchDomain1SecurityGroup.GroupId"));
    assert!(hole.contains(
        "SourceSecurityGroupId: !GetAtt DeliveryStream1ToSearchDomain1SecurityGroup.GroupId"
    ));
    assert!(hole.contains("FromPort: 443") && !out.code.contains("CidrIp"));
    let policy = block(&out, "DeliveryStream1ToSearchDomain1Policy");
    assert!(policy.contains("- !Ref DeliveryStream1Role"));
    assert!(policy.contains("es:ESHttpPut") && policy.contains("ec2:CreateNetworkInterface"));
    assert!(policy.contains("${SearchDomain1.Arn}/deliverystream1*/_stats"));
    // ドメインを消す・設定を変える権限は付けない
    assert!(
        !policy.contains("es:Delete") && !policy.contains("es:Update") && !policy.contains("es:*")
    );
    let p = out.permissions.iter().find(|p| p.edge == "e2").unwrap();
    assert_eq!(
        (p.who.as_str(), p.what.as_str()),
        ("firehose-1", "opensearch-1")
    );
    assert_eq!(p.verbs, ["write"]);
}

#[test]
fn opensearch_だけにつないだときは_s3_が要ることを知らせる() {
    let mut g = load("firehose_opensearch");
    let out = generate(&g);
    assert!(!out.code.contains("DeliveryStream2"));
    let n = out
        .notices
        .iter()
        .find(|n| n.ids[0] == "firehose-2")
        .unwrap();
    assert_eq!(
        (n.kind, n.ids.as_slice()),
        ("pending", &["firehose-2".to_string(), "e5".into()][..])
    );
    assert!(
        n.text
            .contains("届けられなかったレコードの置き場として S3 が要る")
    );
    assert!(n.text.contains("S3 にもつなぐと出ます"));
    g.lang = "en".into();
    let out = generate(&g);
    let n = out
        .notices
        .iter()
        .find(|n| n.ids[0] == "firehose-2")
        .unwrap();
    assert!(n.text.contains("Connect it to S3 as well"));
}

#[test]
fn 配信先のドメインは_1_つだけで_2_つめはお知らせする() {
    let out = generate(&load("firehose_opensearch"));
    assert!(!out.code.contains("DeliveryStream1ToSearchDomain2"));
    assert!(out.permissions.iter().all(|p| p.edge != "e4"));
    let n = out.notices.iter().find(|n| n.ids == ["e4"]).unwrap();
    assert_eq!(n.kind, "pending");
    assert!(n.text.contains("「予備」") && n.text.contains("「検索」に配信しています"));
}

#[test]
fn コードに出ないドメインにつないでも_s3_への配信は変わらない() {
    // 箱の外の OpenSearch は出ない。Firehose は、S3 だけへ配信する
    let out = generate(&load("firehose_wired"));
    let stream = block(&out, "DeliveryStream1");
    assert!(stream.contains("ExtendedS3DestinationConfiguration:"));
    assert!(!stream.contains("Amazonopensearchservice") && !out.code.contains("SearchDomain1"));
    let n = out
        .notices
        .iter()
        .find(|n| n.ids[0] == "opensearch-1")
        .unwrap();
    assert_eq!(
        (n.kind, n.ids.as_slice()),
        ("pending", &["opensearch-1".to_string(), "e4".into()][..])
    );
}
