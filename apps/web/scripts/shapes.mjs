// CloudFormation のリソーススキーマから、CDK と Terraform に書き出すときに要る「値の形」の表を作る。
// 使い方: node scripts/shapes.mjs <スキーマを展開したフォルダ>
//   スキーマ: https://schema.cloudformation.us-east-1.amazonaws.com/CloudformationSchema.zip
// 出力: packages/engine/data/shapes.json
//
// 形の書き方（キーは CloudFormation のプロパティ名）:
//   "s" 文字列、"n" 数、"b" 真偽値
//   "j" 形の決まっていない JSON（IAM のポリシーなど）。キーの名前は変えない
//   "m" 名前を自由に付けるマップ（環境変数など）。キーの名前は変えない
//   {"*": 形} 値の形が決まっているマップ
//   {プロパティ名: 形, ...} 決まった項目を持つオブジェクト。キーの名前は書き出す形式に合わせて変える
// 配列は、要素の形で書く（配列かどうかは、値を見れば分かる）。
// 文字列だけのオブジェクトなど、変えなくてよいものは省く。省いたところは、オブジェクトとして扱う。

import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const dir = process.argv[2];
if (!dir) {
  console.error("使い方: node scripts/shapes.mjs <スキーマのフォルダ>");
  process.exit(1);
}

/** エンジン（packages/engine）が出すリソースの種類。足したら、ここにも足す（テストが確かめる）。 */
const TYPES = [
  "AWS::ApiGatewayV2::Api",
  "AWS::ApiGatewayV2::ApiMapping",
  "AWS::ApiGatewayV2::Authorizer",
  "AWS::ApiGatewayV2::DomainName",
  "AWS::ApiGatewayV2::Integration",
  "AWS::ApiGatewayV2::Route",
  "AWS::ApiGatewayV2::Stage",
  "AWS::AppRunner::Service",
  "AWS::AppSync::ApiKey",
  "AWS::AppSync::DataSource",
  "AWS::AppSync::DomainName",
  "AWS::AppSync::DomainNameApiAssociation",
  "AWS::AppSync::GraphQLApi",
  "AWS::AppSync::GraphQLSchema",
  "AWS::CertificateManager::Certificate",
  "AWS::CloudFront::Distribution",
  "AWS::CloudFront::OriginAccessControl",
  "AWS::Cognito::UserPool",
  "AWS::Cognito::UserPoolClient",
  "AWS::DynamoDB::Table",
  "AWS::EC2::EIP",
  "AWS::EC2::Instance",
  "AWS::EC2::InternetGateway",
  "AWS::EC2::NatGateway",
  "AWS::EC2::Route",
  "AWS::EC2::RouteTable",
  "AWS::EC2::SecurityGroup",
  "AWS::EC2::SecurityGroupIngress",
  "AWS::EC2::Subnet",
  "AWS::EC2::SubnetRouteTableAssociation",
  "AWS::EC2::VPC",
  "AWS::EC2::VPCGatewayAttachment",
  "AWS::ECS::Cluster",
  "AWS::ECS::Service",
  "AWS::ECS::TaskDefinition",
  "AWS::EFS::AccessPoint",
  "AWS::EFS::FileSystem",
  "AWS::EFS::MountTarget",
  "AWS::ElastiCache::CacheCluster",
  "AWS::ElastiCache::ReplicationGroup",
  "AWS::ElastiCache::SubnetGroup",
  "AWS::ElasticLoadBalancingV2::Listener",
  "AWS::ElasticLoadBalancingV2::ListenerRule",
  "AWS::ElasticLoadBalancingV2::LoadBalancer",
  "AWS::ElasticLoadBalancingV2::TargetGroup",
  "AWS::Events::EventBus",
  "AWS::Events::Rule",
  "AWS::IAM::InstanceProfile",
  "AWS::IAM::Policy",
  "AWS::IAM::Role",
  "AWS::Kinesis::Stream",
  "AWS::KinesisFirehose::DeliveryStream",
  "AWS::Lambda::EventSourceMapping",
  "AWS::Lambda::Function",
  "AWS::Lambda::Permission",
  "AWS::Logs::LogGroup",
  "AWS::OpenSearchService::Domain",
  "AWS::RDS::DBCluster",
  "AWS::RDS::DBInstance",
  "AWS::RDS::DBSubnetGroup",
  "AWS::Route53::HostedZone",
  "AWS::Route53::RecordSet",
  "AWS::S3::Bucket",
  "AWS::S3::BucketPolicy",
  "AWS::SecretsManager::Secret",
  "AWS::SES::EmailIdentity",
  "AWS::SES::ReceiptRule",
  "AWS::SES::ReceiptRuleSet",
  "AWS::SNS::Subscription",
  "AWS::SNS::Topic",
  "AWS::SNS::TopicPolicy",
  "AWS::SQS::Queue",
  "AWS::SQS::QueuePolicy",
  "AWS::StepFunctions::StateMachine",
  "AWS::WAFv2::WebACL",
  "AWS::WAFv2::WebACLAssociation",
];

const file = (type) => `${type.toLowerCase().replaceAll("::", "-")}.json`;
const last = (p) => p.split("/").at(-1);

/** 形を求める。`seen` は、たどっている途中の定義（入れ子が自分自身を含むものは、そこで止める）。 */
function shape(s, raw, seen) {
  let p = raw;
  let name = null;
  if (p.$ref?.startsWith("#/definitions/")) {
    name = last(p.$ref);
    if (seen.has(name)) return null;
    p = { ...s.definitions[name], ...p };
    delete p.$ref;
  }
  const next = name ? new Set([...seen, name]) : seen;
  const types = Array.isArray(p.type) ? p.type : p.type ? [p.type] : [];
  if (types.includes("array") || p.items) return p.items ? shape(s, p.items, next) : "s";
  // 文字列でも書ける JSON（ポリシーなど）
  if (types.includes("object") && types.length > 1) return "j";
  if (p.properties) {
    const out = {};
    for (const [k, v] of Object.entries(p.properties)) {
      const child = shape(s, v, next);
      if (child) out[k] = child;
    }
    return Object.keys(out).length ? out : null;
  }
  const values = p.patternProperties ? Object.values(p.patternProperties)[0] : null;
  if (values || (typeof p.additionalProperties === "object" && p.additionalProperties.type)) {
    const v = shape(s, values ?? p.additionalProperties, next);
    return v && typeof v === "object" ? { "*": v } : "m";
  }
  if (types.includes("object")) return "j";
  for (const branch of [p.oneOf, p.anyOf].filter(Boolean)) {
    // どれかの形をとる値。オブジェクトの形なら、項目を足しあわせる
    const all = branch.map((b) => shape(s, { ...b, type: b.type ?? p.type }, next));
    const objects = all.filter((a) => a && typeof a === "object");
    if (objects.length) return Object.assign({}, ...objects);
    if (all.includes("j")) return "j";
  }
  if (types.includes("integer") || types.includes("number")) return "n";
  if (types.includes("boolean")) return "b";
  return "s";
}

const out = {};
for (const type of TYPES) {
  const s = JSON.parse(readFileSync(join(dir, file(type)), "utf8"));
  const props = {};
  for (const [k, v] of Object.entries(s.properties)) {
    const child = shape(s, v, new Set());
    // 文字列も残す（数や真偽値が来たときに、文字列にするため）
    props[k] = child ?? {};
  }
  out[type] = props;
}
writeFileSync(
  new URL("../../../packages/engine/data/shapes.json", import.meta.url),
  `${JSON.stringify(out)}\n`,
);
console.log(`${TYPES.length} 種類`);
