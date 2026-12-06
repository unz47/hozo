# engine

図（部品・線・入れ子）を、CloudFormation（YAML）・CDK（TypeScript）・Terraform（HCL）に変換する。ブラウザ（WASM）と、コマンドライン・CI で同じコードを使う。

## ファイル

| 場所 | 役割 |
|---|---|
| `src/model.rs` | 画面とやりとりするデータ（`Graph`・`Node`・`Edge`、結果の `Output`） |
| `src/ir.rs` | 中間データ（`Resource`、値の `Val`）と、値を作る関数（`s`・`map`・`list`・`r`・`att`・`sub`・`zone`・`owned`） |
| `src/build.rs` | 段取りだけ。部品ごとの決まりは持たない。できたテンプレートの検査（`cycle`・`dangling`・`duplicates`）もここ |
| `src/parts/<kind>.rs` | **部品ごとの決まり。部品を足すときに書くのは、ここだけ** |
| `src/parts/mod.rs` | `Part` トレイト（`prefix`・`emits`・`emit`・`outgoing`・`incoming`）と、種類 → ファイルの登録（29 種ぶん書いてある。触らない） |
| `src/wire.rs` | 部品のファイルから使う共通の道具（`Ctx`・`Wire`・`Out`） |
| `src/network.rs` | VPC の中の部品が使う共通の道具（サブネットを引く、セキュリティグループ、線が穴をあける）と、サブネットの割りふり |
| `src/cfn.rs` | リソースの一覧を YAML に書き出す |
| `src/cdk.rs` | リソースの一覧を CDK（L1 コンストラクト）に書き出す。参照される側を先に並べる |
| `src/tf.rs` | リソースの一覧を Terraform（awscc プロバイダ）に書き出す。疑似パラメータは変数とデータソースにする |
| `src/tf_aws.rs` | awscc にない 8 種類（CloudFront、Cognito のユーザープール、WAF、IAM ポリシー、SNS・SQS のポリシー、SES の受信ルール、AppSync のスキーマ）を、手で aws プロバイダに対応させる |
| `src/shape.rs` | 値の形の表（`data/shapes.json`。`apps/web/scripts/shapes.mjs` で CFN のスキーマから作る）と、名前の書きかえ（CDK の `camelCase`、awscc の `snake_case`） |

## 変換の流れ（`build::build`）

1. 論理 ID を振る（`prefix()` が `Some` を返す部品だけ。例：`lambda-1` → `Function1`）
2. まだコードに出ない部品を、お知らせ（`pending`）にまとめる
3. 線を回す。両端が対応済みで、target がテンプレートに出る（`emits`）線だけを扱い、決まり（下）で 1 つのファイルに渡す。source が処理の部品で、それが出ないときも飛ばす
4. 処理の部品以外のリソースを出す（`emit`）。リソース側のポリシー（キュー・バケット・トピック）は、ここで 1 つにまとめて出る
5. 環境変数のうち、足すと循環するものを外す
6. 処理の部品（lambda、ecs、ec2、apprunner）のリソースを出す（`emit`）
7. 並べる。リソースは「部品 → 権限 → 配線」、その中は図の部品の順、そのあと線の順。お知らせは `pending` が先

## 部品を足す手順

書くのは `src/parts/<kind>.rs` と、テスト（`tests/<kind>.rs`、`tests/graphs/<kind>.json`）だけ。図の側の決まり（つながる相手、項目の名前と値）は `apps/web/src/parts.ts` の `TARGETS`・`FIELDS` を読む（変更はしない）。

### 1. 「対応済み」にする

`prefix()` で論理 ID の接頭辞を返すと、その部品は対応済みになる。`None`（初期値）のあいだは「まだコードに出ない部品」として、お知らせに出る。

```rust
impl Part for Def {
    fn prefix(&self) -> Option<&'static str> {
        Some("Topic") // sns-1 → Topic1
    }
}
```

接頭辞は、ほかの部品と重ならないものにする（使用中：`Function`・`Table`・`Bucket`・`Queue`・`Topic`・`Bus`・`Api`・`UserPool`・`StateMachine`・`Model`・`Stream`・`DeliveryStream`・`Distribution`・`Zone`・`WebAcl`・`GraphqlApi`・`Secret`・`Identity`・`Service`・`Vpc`・`Subnet`・`Nat`・`LoadBalancer`・`EcsService`・`Instance`・`Database`・`Cache`・`SearchDomain`・`FileSystem`）。部品に付随するリソースの ID は `{id}Role`・`{id}Policy`・`{id}Stage` のように後ろに足す。`{id}Policy` は、リソース側のポリシー（下）のために空けておく。

#### 条件がそろうまで出ない部品：`emits`

主なリソース（論理 ID が `cx.lid` のもの）を、条件がそろうまで出さない部品がある（配信先のない Firehose、配信元のない CloudFront、ドメインが空の Route 53、種類がスケジュールの EventBridge、モデルが空の Bedrock、同じドメインの 2 つめの SES）。そういう部品は `emits` で `false` を返す。

```rust
fn emits(&self, cx: &Ctx, n: &Node) -> bool {
    destination(cx, n).is_some() // 配信先があるか
}
```

- **出ない部品を target にする線は、どのファイルにも届かない**（`build` が飛ばす）。ほかの部品のファイルは、相手が出るかを確かめなくてよい。`!Ref` や `!GetAtt` で指してよいのは、届いた線の相手だけ
- 出ない部品が source の線は、その部品の `outgoing` に届く。自分で確かめる（`cx.emits(w.src)`）。スケジュールのように、主なリソースがなくても出せる線があるため
- 処理の部品（ecs・ec2 など）が出ないときは、そこから出る線も届かない（相手の `incoming` は、ロールがある前提で書いてあるため）。お知らせの `ids` に、線（`cx.line_ids(n)`）も入れる
- **理由のお知らせ（`pending`）は、出ない側の部品が `emit` で出す**。「何をすれば出るか」を書き、`ids` には部品と、つないである線（`cx.line_ids(n)`）を入れる
- `emits` は線を回す前に呼ばれる。図（`cx.lines_from(n)`、`n` の項目など）だけを見て決める。`cx.facts` はまだ空
- 「出るが、この線は受けられない」（入力元が Kinesis の Firehose へ直接送る、FIFO へ送る、相手を 1 つしか持てない）は `emits` では表せない。線を書く側が相手のファイルの関数（`firehose::accepts_put`、`sns::is_fifo` など）で確かめ、出さない線はお知らせに出す。**線は、コードかお知らせのどちらかに必ず現れること**（`tests/combos.rs` が確かめる）

### 2. 部品が出すリソース：`emit`

```rust
fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
    let mut p = vec![("VisibilityTimeout", Val::Num(n.number("visibility", 30, 0, 43200)))];
    if n.flag("fifo", false) {
        p.push(("FifoQueue", Val::Bool(true)));
    }
    out.add(cx.part(n, "AWS::SQS::Queue", map(p)));
}
```

- 項目の値は `n.text(key)`・`n.flag(key, 初期値)`・`n.number(key, 初期値, 最小, 最大)` で読む
- 部品そのもののリソースは `cx.part(n, 型, props)` で作る（論理 ID は `cx.lid(&n.id)`、コメントは呼び名）
- 付随するリソース（ロールなど）は `Resource::new(論理 ID, 型, Group, &n.id, コメント, props)`。`DependsOn` は `.after(vec![...])`
- パラメータは `out.param(名前, 定義)`、お知らせは `out.notice("adjusted" か "pending", 文, 関係する ID)`。文は `cx.en` で英語と日本語を出し分け、「なぜ」を必ず入れる
- 並び順（`order`）は `out.add` が入れる。自分では入れない
- **`emit` は、同じ入力に同じものを出すこと**。処理の部品の `emit` は、何を待つかを調べるために、環境変数なしで試しに 1 回余分に呼ばれる（その分の出力は捨てる）

### 3. 線：どのファイルが処理するか

決まりは 1 つ。

- **source が処理の部品（lambda、ecs、ec2、apprunner）なら、target 側のファイルの `incoming`**
- **それ以外は、source 側のファイルの `outgoing`**

| 線 | 書く場所 |
|---|---|
| lambda → dynamodb | `dynamodb.rs` の `incoming` |
| lambda → lambda | `lambda.rs` の `incoming` |
| sqs → lambda | `sqs.rs` の `outgoing` |
| dynamodb → lambda | `dynamodb.rs` の `outgoing` |
| s3 → sqs | `s3.rs` の `outgoing` |

- 両端が対応済みの線だけが届く。同じ向きの重複は 1 本にまとまっている
- `incoming` は、どの処理の部品から来ても同じに書く（ロールの持ち主は道具が決める）
- `outgoing` は `w.dst.kind` で相手を見分ける。知らない相手は何もしない（黙って飛ばす）
- 線から出るリソースの論理 ID は `w.id("Policy")`（`{source}To{target}Policy`）の形にそろえる

#### 例：lambda → dynamodb（`dynamodb.rs`）

処理の部品のロールにポリシーを付け、環境変数で場所を教える。

```rust
fn incoming(&self, _cx: &Ctx, w: &Wire, out: &mut Out) {
    let z = &w.z; // target（テーブル）の論理 ID
    let mut actions = Vec::new();
    if w.read {
        actions.extend(["dynamodb:GetItem", "dynamodb:Query"]);
    }
    if w.write {
        actions.extend(["dynamodb:PutItem", "dynamodb:DeleteItem"]);
    }
    let target = list(vec![att(z, "Arn"), sub(&format!("${{{z}.Arn}}/index/*"))]);
    // source のロールに付く。「誰が・何に・何をできるか」も記録される
    w.policy(out, w.src, w.verbs(), vec![statement(&actions, target)]);
    // source の環境変数になる
    w.env(out, "TABLE_NAME", r(z));
}
```

#### 例：s3 → lambda（`s3.rs`）

線の処理で権限のリソースを出し、バケット本体に入れる設定は「伝えること」（`Fact`）にして `emit` へ渡す。

```rust
fn outgoing(&self, _cx: &Ctx, w: &Wire, out: &mut Out) {
    if w.dst.kind != "lambda" {
        return;
    }
    let props = map(vec![
        ("Action", s("lambda:InvokeFunction")),
        ("FunctionName", att(&w.z, "Arn")),
        ("Principal", s("s3.amazonaws.com")),
        ("SourceAccount", r("AWS::AccountId")),
    ]);
    let res = w.resource("Permission", "AWS::Lambda::Permission", Group::Permission, props);
    let id = res.id.clone();
    out.add(res);
    // ロール以外で許したことの記録
    w.permit(out, w.src, vec!["invoke"], &["lambda:InvokeFunction"], &id);
    // バケット（w.src）に伝える。値は相手の ARN、先に要るのは上の許可
    w.tell(out, w.src, "notify.lambda", att(&w.z, "Arn"), vec![id]);
}

fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
    let mut depends_on = Vec::new();
    let items: Vec<Val> = cx
        .facts(n, "notify.lambda")
        .iter()
        .map(|f| {
            depends_on.extend(f.depends_on.iter().cloned());
            // owned で、この部分がどの線から来たかの印を付ける（画面で線と行を対応づける）
            owned(&f.edge, map(vec![("Event", s("s3:ObjectCreated:*")), ("Function", f.value.clone())]))
        })
        .collect();
    // … items があれば NotificationConfiguration に入れる
    out.add(cx.part(n, "AWS::S3::Bucket", map(p)).after(depends_on));
}
```

#### 例：リソース側のポリシー（s3 → sqs、sns → sqs、cloudfront → s3、ses → s3、s3 → sns、ses → sns）

キュー・バケット・トピックのポリシーは、1 つのリソースに 1 つしか持てない。線ごとに出すと、あとのものが前を上書きする。そのため、線はステートメントを足すだけにして、持ち主の部品が 1 つ（`{キュー}Policy` など）にまとめて出す。

```rust
// 線の側（s3.rs の outgoing）：キュー（w.dst）のポリシーに足す。返り値は `Queue1Policy`
let id = w.allow(out, w.dst, w.src, vec!["send"], &["sqs:SendMessage"], st);
w.tell(out, w.src, "notify.sqs", att(z, "Arn"), vec![id]); // 通知の設定は、ポリシーを待つ

// 持ち主の側（sqs.rs の emit）：足されていれば、1 つにまとめて出す
if let Some(res) = cx.resource_policy(n, "AWS::SQS::QueuePolicy", "Queues", &comment) {
    out.add(res);
}
```

- 中身が同じステートメントは 1 つになり、もとになった線の印がすべて付く
- ステートメントの条件に相手の ARN を書くと、相手がこのポリシーを待つときに待ちあいになる。そのときはアカウント（`aws:SourceAccount`）で絞る
- トピックへは `sns::allow_publish` を使う（中で `w.allow` を呼ぶ）
- 新しい部品が同じ種類のポリシー（`AWS::SQS::QueuePolicy`・`AWS::S3::BucketPolicy`・`AWS::SNS::TopicPolicy`）を自分で出してはいけない

`w.tell` の相手は、線のどちらの端でもよい（相手の部品のリソースに設定を足したいときは `w.dst` や `w.src` を渡す）。キーは読む側の部品が決め、そのファイルの先頭のコメントに書いておく。ほかの部品のファイルに設定を足してもらいたいときは、そのコメントを見てキーを合わせる。

### 4. 共通の道具（`src/wire.rs`）

`Ctx`（図を読む）

| 道具 | 内容 |
|---|---|
| `cx.en` | 言葉が英語か |
| `cx.lid(id)` / `cx.lid_of(id)` | 論理 ID。`lid` はコードになる部品にだけ使う。`lid_of` は、ならない部品に `None` を返す |
| `cx.title(id)` | 画面での呼び名 |
| `cx.node(id)`・`cx.nodes()` | ID から部品を引く・図の部品すべて |
| `cx.emits(n)` | この部品の主なリソースがテンプレートに出るか |
| `cx.lines_into(n)`・`cx.lines_from(n)`・`cx.line_ids(n)` | この部品につながる線（相手が対応済みのもの。同じ向きの重複は 1 本） |
| `cx.parent_of(n)`・`cx.vpc_of(n)`・`cx.subnet_of(n)`・`cx.box_of(n, kind)` | 入っている箱 |
| `cx.children_of(n)` | 箱のすぐ内側の部品 |
| `cx.role_of(n)` | 部品が持つロールの論理 ID（処理の部品と、apigw・appsync・firehose・stepfunctions） |
| `cx.envs(n)` | 処理の部品に届いた環境変数（名前と値）。自分のリソースに入れる |
| `cx.facts(n, key)` | この部品に伝えられたこと（線の順） |
| `cx.part(n, typ, props)` | 部品そのもののリソース |
| `cx.resource_policy(n, typ, attach, comment)` | この部品のリソース側のポリシー（`w.allow` で足されたものをまとめる） |
| `cx.notice_boxed(n, out)` | 「箱の中だが、VPC の設定はまだ出ない」のお知らせ（VPC につなぐ部品は、代わりに `network::notice_unplaced` を使う） |

`Wire`（1 本の線）

| 道具 | 内容 |
|---|---|
| `w.src`・`w.dst`・`w.edge` | 両端の部品と、線 |
| `w.a`・`w.z` | source・target の論理 ID |
| `w.read`・`w.write`・`w.verbs()` | 線の「何をするか」 |
| `w.comment` | 「A → B」 |
| `w.id(suffix)`・`w.resource(suffix, typ, group, props)` | 線から出るリソース |
| `w.policy(out, who, verbs, statements)` | `who` のロール（`role_id` の決まりの ID）にポリシーを付ける。返すのはポリシーの論理 ID |
| `w.allow(out, on, who, verbs, actions, statement)` | `on` のリソース側のポリシーにステートメントを足す。返すのはポリシーの論理 ID |
| `w.permit(out, who, verbs, actions, resource)` | ロール以外で許したことを記録する |
| `w.env(out, base, value)` | source に環境変数を足す。同じ種類の相手が複数あれば、名前に相手の論理 ID が付く |
| `w.tell(out, to, key, value, depends_on)` | 部品に伝える |

そのほか：`statement(actions, resource)`・`document(statements)`・`collect_actions`、`is_compute(kind)`、`role_id(kind, lid)`、`env_holder_id(kind, lid)`。

### 5. 処理の部品（ecs、ec2、apprunner）を足すとき

- ロールの論理 ID は決めてある：lambda `{id}Role`、ecs `{id}TaskRole`、ec2 `{id}Role`、apprunner `{id}InstanceRole`。`emit` で、`cx.role_of(n)` の ID のロールを必ず出す（ポリシーがそこを指す）
- 環境変数は `cx.envs(n)` を読んで、自分のリソースに入れる。入れるリソースの論理 ID は `env_holder_id` のとおりにする（ecs は `{id}TaskDefinition`、ほかは `{id}`）。循環の検査がこの ID を見る

### 6. VPC の中の部品を足す手順（rds・elasticache・alb・ecs・ec2・opensearch・efs）

箱（`vpc`・`subnet`）と `natgw` は対応済み。VPC の中の部品は、`src/network.rs` の道具で、置かれた場所を引き、セキュリティグループを出し、線で穴をあける。実装の例は `src/parts/lambda.rs`（箱の外でも動く部品）、道具の使い方のテストは `src/network.rs` の末尾にある。

#### 図の決まりと、箱が出すもの

- 図では、サブネットは VPC の中にだけ、部品はサブネットの中にだけ入る（VPC にじかには入らない）。エンジンには、箱の外・VPC にじか・図にない箱、も届くので、どれでも壊れないようにする（`network::place` が `None` を返す）
- VPC：`AWS::EC2::VPC`（`!Ref {Vpc}` が VPC の ID）。パブリックのサブネットがあれば、`{Vpc}InternetGateway`・`{Vpc}GatewayAttachment`・`{Vpc}PublicRouteTable`・`{Vpc}PublicRoute`
- サブネット：`AWS::EC2::Subnet`（`!Ref {Subnet}` がサブネットの ID）と、`{Subnet}RouteTableAssociation`。`MapPublicIpOnLaunch` は付けない。公開の IP アドレスが要る部品は、自分のリソースで指定する
- NAT ゲートウェイ：パブリックのサブネットに置かれたときだけ出る。`{Nat}`・`{Nat}Eip`、出口にするサブネットがあれば `{Nat}RouteTable`・`{Nat}Route`
- アベイラビリティゾーンは図からは決まらないので、VPC の中で、種類（パブリック／プライベート）ごとに、置いた順に 2 つ（`network::ZONES`）へ振り分ける（`!Select [0, !GetAZs ""]` と `[1, …]`。値は `ir::zone(i)`）
- サブネットの CIDR が VPC の範囲の外か、先に置いたものと重なるときは、同じ大きさの空きへ移す。読めない CIDR と、空きがないサブネットは出ない（`place` は `None`）
- プライベートのサブネットは、同じ VPC に NAT ゲートウェイがあれば、そこを外への出口にする（同じゾーンのものを優先）。なければ、外へは出られない
- 図にないのに足したもの（ゲートウェイ、経路、Elastic IP、セキュリティグループ、ゾーンの振り分け、CIDR の変更）は、VPC が 1 件の `adjusted` にまとめて出す。**部品の側で、同じことをお知らせに出さない**
- インターネットゲートウェイに頼るリソース（公開の IP アドレスを持つインスタンス・ロードバランサーなど）には、`.after(vec![format!("{}GatewayAttachment", here.vpc_id)])` を付ける（CloudFormation の決まり。`natgw.rs` の Elastic IP が例）

#### 1. 置かれた場所を引く：`network::place`

```rust
fn emits(&self, cx: &Ctx, n: &Node) -> bool {
    network::place(cx, n).is_some() // VPC の中でしか動かない部品は、置かれるまで出ない
}

fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
    let Some(here) = network::place(cx, n) else {
        network::notice_unplaced(cx, n, out); // 「サブネットの箱に置くと出ます」
        return;
    };
    // here.subnet_id・here.vpc_id（論理 ID。`r(&here.subnet_id)` でサブネットの ID）
    // here.public（パブリックのサブネットか）、here.zone（ゾーンの番号）、here.nat（外への出口の NAT ゲートウェイ）
}
```

- `place` は、コードに出るサブネットのすぐ内側にあるときだけ `Some`。図だけを見て決まるので、`emits` からも使える
- `notice_unplaced` は、お知らせが重ならないように自分で判断する。置かれていれば何も出さない。入っているサブネット（か VPC）がコードに出ないときも出さない（箱の側のお知らせに、中の部品と線が入っている）。箱の外でも動く部品（`emits` が `true` のもの）は、VPC にじかに置かれたときだけ「つないでいません」と出す
- 箱の外でも動く部品（lambda のように）にするなら、`emits` は書かず、`place` が `Some` のときだけ VPC の設定を足す

#### 2. 2 つのゾーンのサブネットが要る部品：`network::spread`

rds のサブネットグループ、alb などは、2 つのアベイラビリティゾーンのサブネットが要る（elasticache は 1 つでも出す。2 つあれば両方をサブネットグループに入れる）。

```rust
fn emits(&self, cx: &Ctx, n: &Node) -> bool {
    network::spread(cx, n).len() >= network::ZONES
}

fn emit(&self, cx: &Ctx, n: &Node, out: &mut Out) {
    let Some(here) = network::place(cx, n) else {
        return network::notice_unplaced(cx, n, out);
    };
    let subnets = network::spread(cx, n); // ["Subnet2", "Subnet3"]：先頭は自分のサブネット
    if subnets.len() < network::ZONES {
        return network::notice_one_zone(cx, n, out); // 「同じ VPC に、プライベートのサブネットをもう 1 つ置くと出ます」
    }
    let ids = list(subnets.iter().map(|id| r(id)).collect());
    // … SubnetIds: ids
}
```

- 集めるのは、同じ VPC の、同じ種類（パブリック／プライベート）のサブネット。ゾーンごとに 1 つ（alb は、同じゾーンのサブネットを 2 つ受けつけない）
- **足りないとき、サブネットを勝手に増やさない**。部品を出さずに、`notice_one_zone` で知らせる（`ids` に、部品と線が入る）
- 1 つのゾーンでも動く部品（1 台だけの ec2、efs のマウントターゲットなど）は、`here.subnet_id` だけを使えばよい

#### 3. セキュリティグループ：`network::security_group`

```rust
let group = network::security_group(cx, n, out); // Some(!GetAtt {id}SecurityGroup.GroupId)
```

- 部品 1 つに 1 つ、`{id}SecurityGroup`（`network::security_group_id(cx, n)`）。外向きは既定（すべて許可）、内向きは空
- **サブネットに置かれて、コードに出る部品は、`emit` で必ず 1 回呼ぶ**。線の相手が、このグループを指す（呼ばないと、参照の検査で落ちる）
- グループの本体に、ほかのグループを書かない（お互いを書くと、待ちあいになる）。内向きは、次の `open` が別のリソースとして足す
- VPC の外から受ける入口（インターネット向けの alb の 80・443 など）は線ではないので、その部品のファイルが、自分のグループへの `AWS::EC2::SecurityGroupIngress`（`CidrIp`）を出し、だれでも届くことを `adjusted` で知らせる

#### 4. 線が穴をあける：`network::open`

「source の部品から target の部品へ、このポートで届く」を、`{source}To{target}Ingress`（`AWS::EC2::SecurityGroupIngress`）として出す。target のグループに、source のグループからの内向きを足す。

```rust
// rds.rs（例）：処理の部品 → データベース
fn incoming(&self, cx: &Ctx, w: &Wire, out: &mut Out) {
    if let Err(why) = network::open(cx, w, out, 5432) {
        // source が VPC の外、別の VPC、など。線のほかのもの（ポリシー、環境変数）も出さない
        return network::notice_blocked(cx, w, out, why);
    }
    w.env(out, "DB_HOST", att(&w.z, "Endpoint.Address"));
}
```

- 返り値は、`Ok(論理 ID)` か `Err(Blocked::SourceOutside｜TargetOutside｜OtherVpc)`。届かないときは何も出さないので、呼ぶ側が `notice_blocked` で知らせる（線は、コードかお知らせのどちらかに必ず現れること）
- 向きは、線の source → target。source が処理の部品でない線（alb → ecs など）は、source 側の `outgoing` から同じように呼ぶ
- `open` は、両端のグループ（`{id}SecurityGroup`）があるものとして指す。相手が出るか（`cx.emits`）は、`incoming` なら `build` が確かめている（target も、処理の部品の source も）。`outgoing` から呼ぶときは、自分（source）が出ることを自分で確かめる
- 1 本の線で 2 つ以上のポートが要るときは、`open` を使わず、`w.resource("Ingress2", …)` で足す

#### 5. 処理の部品（ecs・ec2）が、VPC の外へ出る線

DynamoDB・S3・SQS などは VPC の外にあり、VPC の中からは、外への出口（NAT ゲートウェイか、公開の IP アドレス）がないと届かない。出口がないのに線があるときは、`emit` で次を呼ぶと、線をまとめた `pending` が 1 件出る（NAT ゲートウェイを勝手に足さない。線のコードはそのまま出す）。

```rust
// 最後の引数：パブリックのサブネットに置かれたとき、公開の IP アドレスを持つか（関数は持てないので false）
network::notice_no_way_out(cx, n, out, false);
```

#### 6. 最小の利用例（lambda → VPC の中の何か）

`src/network.rs` のテストは、同じ VPC の 2 つのサブネットに置いた関数どうしの線で、道具をじかに呼んでいる。

```rust
let g: Graph = serde_json::from_str(r#"{"nodes": [
    {"id": "vpc-1", "kind": "vpc"},
    {"id": "subnet-1", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.0.0/24"}},
    {"id": "subnet-2", "kind": "subnet", "parent": "vpc-1", "props": {"cidr": "10.0.1.0/24"}},
    {"id": "lambda-1", "kind": "lambda", "parent": "subnet-1"},
    {"id": "lambda-2", "kind": "lambda", "parent": "subnet-2"}
], "edges": [{"id": "e1", "source": "lambda-1", "target": "lambda-2"}]}"#).unwrap();
let cx = Ctx::new(&g);
let mut out = Out::default();
let w = Wire::new(&cx, &g.edges[0], false);

let here = network::place(&cx, w.dst).unwrap();              // subnet_id "Subnet2"、vpc_id "Vpc1"、zone 1
assert_eq!(network::spread(&cx, w.dst), ["Subnet2", "Subnet1"]);
network::security_group(&cx, w.dst, &mut out);                // Function2SecurityGroup
let id = network::open(&cx, &w, &mut out, 5432).unwrap();     // Function1ToFunction2Ingress
```

部品のテスト（`tests/<kind>.rs`）では、図に `vpc`・`subnet`（同じ種類を 2 つ）と、サブネットの中の関数を置き、関数から自分の部品へ線を引く。確かめること：`{自分}SecurityGroup` が出る、`Function1To{自分}Ingress` が出る、箱の外の関数からの線は `pending` になる、サブネットが 1 つのときは部品が出ずに `pending` になる。

#### 7. 組み合わせテストに入れる

`tests/combos.rs` の図には箱が入っている（すべての線の図、線 1 本ずつの図の `_in_nat`・`_in_private`・`_in_public`、乱数の図）。箱に入るのは、いまは関数だけ。VPC の中の部品を足したら、次を直す。

- `nest`：自分の部品も、サブネットに入れる（箱の外では出ない部品は、どの図でも入れる。2 つのゾーンが要るなら、`network` に同じ種類のサブネットを足す）
- `random_graph` の `nests`（箱に入れる種類）と `others`（未対応の部品）
- `すべての線を引いた図では_どの線もコードに現れる` の `never`、線の本数と部品の種類の数

### 7. テスト

- 自分の部品の図を `tests/graphs/<kind>.json` に、テストを `tests/<kind>.rs` に書く（`tests/generate.rs` と同じ書き方。`engine::generate(&graph)` の `code`・`permissions`・`notices` を確かめる）
- `tests/golden.rs` は、既存の図（`all.json`・`small.json`）の出力が 1 バイトも変わっていないことを確かめる。**部品を足しただけなら変わらない**。変わったら、既存の出力を壊している。意図して変えたとき（例：`all.json` にある vpc を対応済みにした）だけ、`UPDATE_GOLDEN=1 cargo test --test golden` で控えを作り直す
- **ほかの部品との組み合わせは `tests/combos.rs` が確かめる**。`tests/graphs/targets.json`（`parts.ts` の `TARGETS`・`FIELDS` を手で写したもの）から、対応済みの部品どうしで引けるすべての線について、(1) すべての線を引いた大きな図、(2) 線 1 本ずつの図（項目の違い・読むだけ／書くだけ・英語を混ぜる）、(3) 種を固定した乱数の図 400 個、を作り、どの図でも次を確かめる。どれにも箱（VPC・サブネット・NAT ゲートウェイ）を混ぜてあり、関数は箱の中にも外にも置かれる
  - 参照（`Ref`・`GetAtt`・`Sub` の `${…}`・`DependsOn`）が、実在するリソースかパラメータを指す（`build::dangling`）
  - 待ちあいがない（`build::cycle`）、論理 ID とパラメータの名前が重複しない（`build::duplicates`）
  - 権限の記録とお知らせが、実在するリソース・部品・線を指す。線が、コードかお知らせのどちらかに現れる
- 部品を足したら：`prefix()` を返すだけで、その部品の線が上の図に入る。`tests/combos.rs` の `variants` に、初期値と違う項目の組を足す。`parts.ts` の `TARGETS`・`FIELDS` が変わっていたら `targets.json` を写しなおす。線の本数を数えているテスト（`引ける線の一覧は…`）の数字も合わせる
- 同じ図を cfn-lint に通すテストは、遅いので `#[ignore]` にしてある（全部で 20 秒ほど。`uvx` が要る）。部品や線を変えたら流す。書き出したテンプレートと図は `target/combos/` に残る：

```sh
cargo test --test combos cfn_lint -- --ignored --nocapture
```

- CDK と Terraform の出力も、同じ図で確かめる（遅いので `#[ignore]`）。CDK は tsc で型を確かめ、合成したテンプレートが CloudFormation の出力と同じ中身かを比べる。Terraform は `terraform validate` に通す。道具はリポジトリの依存に入れず、用意したフォルダを環境変数で渡す（`tests/support/formats.rs` の説明を見る）。cfn-lint・CDK・Terraform の検証は、CI（`.github/workflows/ci.yml`）が push のたびにすべての図で流す。手元で流すのは重いので、ふだんは CI に任せ、流すときは次のとおり：

```sh
# 道具を用意する（1 回だけ）
mkdir -p ~/hozo-tools/cdk && cd ~/hozo-tools/cdk && npm install aws-cdk-lib constructs typescript
mkdir -p ~/hozo-tools/tf && cd ~/hozo-tools/tf && printf 'terraform {\n  required_providers {\n    awscc = { source = "hashicorp/awscc", version = "~> 1.0" }\n    aws   = { source = "hashicorp/aws", version = "~> 6.0" }\n  }\n}\n' > main.tf && terraform init

HOZO_CDK_DIR=~/hozo-tools/cdk cargo test --test combos cdk_ -- --ignored --nocapture
HOZO_TF_DIR=~/hozo-tools/tf cargo test --test combos terraform_ -- --ignored --nocapture
```

- 出すリソースの種類を足したら、`apps/web/scripts/shapes.mjs` の `TYPES` にも足して表を作りなおす（`出すリソースの種類は_どれも形の表にある` が確かめる）。awscc にない種類なら `tf_aws.rs` に対応を書き、`!Ref` が返すものの属性名を `tf.rs` の `ref_attr` に足す

- 生成物の検証（指摘 0 件にする）。cfn-lint 1.61.0 は、引数なしで標準入力を読む（`-` を付けると E0003 で失敗する）：

```sh
cargo run --quiet --bin emit < tests/graphs/<kind>.json | uvx cfn-lint
```

- 最後に `cargo test`、`cargo clippy --all-targets`（警告 0）、`cargo fmt`
