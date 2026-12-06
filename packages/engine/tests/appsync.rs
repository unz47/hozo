use engine::model::Graph;
use engine::{build, generate};

fn load(name: &str) -> Graph {
    let path = format!("{}/tests/graphs/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// 論理 ID `id` のリソースのかたまり（その行から、次の空行まで）。
fn block(code: &str, id: &str) -> String {
    let lines: Vec<&str> = code.lines().collect();
    let start = lines
        .iter()
        .position(|l| *l == format!("  {id}:"))
        .unwrap_or_else(|| panic!("{id} がない"));
    let rest = &lines[start..];
    let end = rest.iter().position(|l| l.is_empty()).unwrap_or(rest.len());
    rest[..end].join(
        "
",
    )
}

#[test]
fn 置いただけで_apiと仮のスキーマが出て_書きかえる前提をお知らせに出す() {
    let out = generate(&load("appsync_alone"));
    assert!(block(&out.code, "GraphqlApi1").contains("Type: AWS::AppSync::GraphQLApi"));
    assert!(block(&out.code, "GraphqlApi1Schema").contains("type Query {"));
    // リゾルバーは図から決められないので出さない
    assert!(!out.code.contains("AWS::AppSync::Resolver"));
    let n = out
        .notices
        .iter()
        .find(|n| n.ids == ["appsync-1"] && n.text.contains("仮のスキーマ"))
        .unwrap();
    assert_eq!(n.kind, "adjusted");
    assert!(n.text.contains("リゾルバー"));
    // データソースがなければ、ロールは出さない
    assert!(!out.code.contains("AWS::IAM::Role"));
}

#[test]
fn 認証がapiキーのときだけ_キーを足して_お知らせに出す() {
    let out = generate(&load("appsync_alone"));
    assert!(block(&out.code, "GraphqlApi1").contains("AuthenticationType: API_KEY"));
    assert!(block(&out.code, "GraphqlApi1ApiKey").contains("ApiId: !GetAtt GraphqlApi1.ApiId"));
    assert!(
        out.notices
            .iter()
            .any(|n| n.kind == "adjusted" && n.text.contains("GraphqlApi1ApiKey"))
    );
    assert!(block(&out.code, "GraphqlApi2").contains("AuthenticationType: AWS_IAM"));
    assert_eq!(out.code.matches("AWS::AppSync::ApiKey").count(), 1);
}

#[test]
fn cognitoを選んだのに線がないときは_iamにして_お知らせに出す() {
    let out = generate(&load("appsync_alone"));
    let api = block(&out.code, "GraphqlApi3");
    assert!(api.contains("AuthenticationType: AWS_IAM"));
    assert!(!api.contains("UserPoolConfig"));
    assert!(
        out.notices
            .iter()
            .any(|n| n.kind == "adjusted" && n.ids == ["appsync-3"] && n.text.contains("IAM"))
    );
}

#[test]
fn cognitoへの線は_ユーザープールでの認証になる() {
    let out = generate(&load("appsync_wired"));
    let api = block(&out.code, "GraphqlApi1");
    assert!(api.contains("AuthenticationType: AMAZON_COGNITO_USER_POOLS"));
    assert!(api.contains("UserPoolId: !Ref UserPool1"));
    assert!(api.contains("AwsRegion: !Ref AWS::Region"));
    assert!(api.contains("DefaultAction: ALLOW"));
    // 認証の行は、線から来たものとして印が付く
    assert!(out.marks.iter().any(|m| m.owner == "e2"));
    // 権限は足さない
    assert!(out.permissions.iter().all(|p| p.edge != "e2"));
}

#[test]
fn 認証がcognito以外でcognitoへの線があれば_追加の認証にする() {
    let out = generate(&load("appsync_wired"));
    let api = block(&out.code, "GraphqlApi2");
    assert!(api.contains("AuthenticationType: AWS_IAM\n"));
    assert!(api.contains("AdditionalAuthenticationProviders:"));
    assert!(api.contains("UserPoolId: !Ref UserPool1"));
    // 追加の認証には DefaultAction を書けない
    assert!(!api.contains("DefaultAction"));
    assert!(
        out.notices
            .iter()
            .any(|n| n.kind == "adjusted" && n.ids.contains(&"e7".to_string()))
    );
}

#[test]
fn 関数への線は_データソースと呼び出す権限になる() {
    let out = generate(&load("appsync_wired"));
    let ds = block(&out.code, "GraphqlApi1ToFunction1DataSource");
    assert!(ds.contains("Type: AWS_LAMBDA"));
    assert!(ds.contains("LambdaFunctionArn: !GetAtt Function1.Arn"));
    assert!(ds.contains("ServiceRoleArn: !GetAtt GraphqlApi1Role.Arn"));
    assert!(ds.contains("- GraphqlApi1ToFunction1Policy"));
    let p = out.permissions.iter().find(|p| p.edge == "e3").unwrap();
    assert_eq!((p.who.as_str(), p.what.as_str()), ("appsync-1", "lambda-1"));
    assert_eq!(p.verbs, ["invoke"]);
    assert_eq!(p.actions, ["lambda:InvokeFunction"]);
    let role = block(&out.code, "GraphqlApi1Role");
    assert!(role.contains("Service: appsync.amazonaws.com"));
    assert!(role.contains("aws:SourceAccount"));
}

#[test]
fn テーブルへの線は_データソースになり_読むだけなら書く権限を出さない() {
    let out = generate(&load("appsync_wired"));
    let ds = block(&out.code, "GraphqlApi1ToTable2DataSource");
    assert!(ds.contains("Type: AMAZON_DYNAMODB"));
    assert!(ds.contains("TableName: !Ref Table2"));
    let read = out.permissions.iter().find(|p| p.edge == "e5").unwrap();
    assert_eq!(read.verbs, ["read"]);
    assert!(
        read.actions
            .iter()
            .all(|a| !a.contains("Put") && !a.contains("Delete"))
    );
    let write = out.permissions.iter().find(|p| p.edge == "e8").unwrap();
    assert_eq!(write.verbs, ["write"]);
    assert!(
        write
            .actions
            .iter()
            .all(|a| !a.contains("Get") && !a.contains("Scan"))
    );
    // ロールは API ごとに 1 つ
    assert!(block(&out.code, "GraphqlApi2ToTable1Policy").contains("- !Ref GraphqlApi2Role"));
    assert_eq!(
        out.code.matches("Service: appsync.amazonaws.com").count(),
        2
    );
}

#[test]
fn コードに出ない相手への線は飛ばし_待ちあいも作らない() {
    let g = load("appsync_wired");
    let out = generate(&g);
    // 箱の外のデータベースは出ない。つないだ線も、そのお知らせに入る
    assert!(
        out.notices
            .iter()
            .any(|n| n.kind == "pending" && n.ids == ["rds-1", "e6"])
    );
    assert!(!out.code.contains("Database1"));
    assert_eq!(out.code.matches("AWS::AppSync::DataSource").count(), 4);
    assert_eq!(build::cycle(&build::build(&g).resources), None);
}

#[test]
fn 英語を選ぶと_お知らせが英語になる() {
    let mut g = load("appsync_alone");
    g.lang = "en".into();
    let out = generate(&g);
    assert!(
        out.notices
            .iter()
            .any(|n| n.text.contains("placeholder schema"))
    );
    // 図の呼び名が日本語の部品を除けば、英語だけになる
    assert!(
        out.notices
            .iter()
            .filter(|n| n.ids == ["appsync-1"])
            .all(|n| n.text.is_ascii())
    );
    assert_eq!(
        out.code.lines().count(),
        generate(&load("appsync_alone")).code.lines().count()
    );
}

/// 部品 `kind` が対応済みか。rds は別の作業で足すので、足されるまでは rds の線のテストを飛ばす。
fn supported(kind: &str) -> bool {
    engine::parts::of(kind).and_then(|p| p.prefix()).is_some()
}

#[test]
fn vpc_の中の_opensearch_への線は_コードに出さずに_直し方を知らせる() {
    let mut g = load("appsync_vpc");
    let out = generate(&g);
    assert!(out.code.contains("SearchDomain1:"));
    assert!(!out.code.contains("GraphqlApi1ToSearchDomain1"));
    assert!(!out.code.contains("AMAZON_OPENSEARCH_SERVICE"));
    assert!(out.permissions.iter().all(|p| p.edge != "e1"));
    let n = out.notices.iter().find(|n| n.ids == ["e1"]).unwrap();
    assert_eq!(n.kind, "pending");
    assert!(
        n.text
            .contains("VPC の中の OpenSearch をデータソースにできない")
    );
    assert!(n.text.contains("あいだに関数を置き"));
    g.lang = "en".into();
    let out = generate(&g);
    let n = out.notices.iter().find(|n| n.ids == ["e1"]).unwrap();
    assert!(n.text.contains("Put a function between them"));
    let built = build::build(&g);
    assert_eq!(build::dangling(&built), Vec::<String>::new());
    assert_eq!(build::cycle(&built.resources), None);
}

#[test]
fn aurora_への線は_data_api_のデータソースと権限になる() {
    if !supported("rds") {
        return;
    }
    let g = load("appsync_vpc");
    let out = generate(&g);
    let ds = block(&out.code, "GraphqlApi1ToDatabase1DataSource");
    assert!(ds.contains("Type: RELATIONAL_DATABASE"));
    assert!(ds.contains("RelationalDatabaseSourceType: RDS_HTTP_ENDPOINT"));
    assert!(ds.contains("DbClusterIdentifier: !GetAtt Database1.DBClusterArn"));
    assert!(ds.contains("AwsSecretStoreArn: !GetAtt Database1.MasterUserSecret.SecretArn"));
    assert!(ds.contains("      - GraphqlApi1ToDatabase1Policy"));
    // 権限は、このクラスターと、その資格情報だけ
    let policy = block(&out.code, "GraphqlApi1ToDatabase1Policy");
    assert!(policy.contains("- !Ref GraphqlApi1Role"));
    assert!(policy.contains(
        "Action: rds-data:ExecuteStatement\n            Resource: !GetAtt Database1.DBClusterArn"
    ));
    assert!(policy.contains(
        "Action: secretsmanager:GetSecretValue\n            Resource: !GetAtt Database1.MasterUserSecret.SecretArn"
    ));
    // データベースに、Data API を有効にしてもらう
    assert!(block(&out.code, "Database1").contains("EnableHttpEndpoint: true"));
    let p = out.permissions.iter().find(|p| p.edge == "e2").unwrap();
    assert_eq!((p.who.as_str(), p.what.as_str()), ("appsync-1", "rds-1"));
    let built = build::build(&g);
    assert_eq!(build::dangling(&built), Vec::<String>::new());
    assert_eq!(build::cycle(&built.resources), None);
}

#[test]
fn data_api_を使えないデータベースへの線は_コードに出さずに_直し方を知らせる() {
    if !supported("rds") {
        return;
    }
    let mut g = load("appsync_vpc");
    let out = generate(&g);
    assert_eq!(out.code.matches("AWS::AppSync::DataSource").count(), 1);
    assert!(
        out.permissions
            .iter()
            .all(|p| p.edge != "e3" && p.edge != "e4")
    );
    // T 系のサイズ
    let n = out.notices.iter().find(|n| n.ids == ["e3"]).unwrap();
    assert_eq!(n.kind, "pending");
    assert!(n.text.contains("T 系のサイズ") && n.text.contains("「小さい台帳」"));
    // Aurora ではない
    let n = out.notices.iter().find(|n| n.ids == ["e4"]).unwrap();
    assert_eq!(n.kind, "pending");
    assert!(n.text.contains("Aurora の Data API") && n.text.contains("エンジンを Aurora にするか"));
    g.lang = "en".into();
    let out = generate(&g);
    assert!(
        out.notices
            .iter()
            .any(|n| n.ids == ["e3"] && n.text.contains("T instance classes"))
    );
    assert!(
        out.notices
            .iter()
            .any(|n| n.ids == ["e4"] && n.text.contains("Change the engine"))
    );
}
