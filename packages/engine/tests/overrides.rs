//! 詳細設計：部品の詳細に書いた CloudFormation のプロパティが、主なリソースに重なる。

use engine::generate_json;

fn run(json: &str) -> serde_json::Value {
    serde_json::from_str(&generate_json(json)).unwrap()
}

#[test]
fn 詳細に書いたプロパティが_主なリソースに入る() {
    // ec2 はサブネットの中でだけ出る
    let out = run(r#"{"nodes":[
      {"id":"vpc-1","kind":"vpc","title":"","props":{"cidr":"10.0.0.0/16"}},
      {"id":"subnet-1","kind":"subnet","title":"","parent":"vpc-1","props":{"cidr":"10.0.0.0/24","scope":"プライベート"}},
      {"id":"ec2-1","kind":"ec2","title":"","parent":"subnet-1","props":{"cfn":{
        "Monitoring": true,
        "CpuOptions": {"ThreadsPerCore": 1},
        "BlockDeviceMappings": [{"DeviceName": "/dev/xvda", "Ebs": {"VolumeSize": 30, "Encrypted": true}}]
      }}}
    ],"edges":[]}"#);
    let code = out["code"].as_str().unwrap();
    assert!(code.contains("Monitoring: true"), "{code}");
    assert!(code.contains("ThreadsPerCore: 1"));
    assert!(code.contains("VolumeSize: 30"));
}

#[test]
fn 図で決まる値は_詳細に書いても変わらず_お知らせに出る() {
    let out = run(r#"{"nodes":[
      {"id":"lambda-1","kind":"lambda","title":"注文","props":{"cfn":{"Role":"arn:aws:iam::123456789012:role/x","MemorySize":1024}}}
    ],"edges":[]}"#);
    let code = out["code"].as_str().unwrap();
    assert!(code.contains("Role: !GetAtt Function1Role.Arn"));
    assert!(code.contains("MemorySize: 1024"));
    let told = out["notices"].as_array().unwrap().iter().any(|n| {
        n["text"]
            .as_str()
            .unwrap()
            .contains("Role は図（線や箱）で決まる")
    });
    assert!(told);
}
