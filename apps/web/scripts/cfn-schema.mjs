// CloudFormation のリソーススキーマから、部品の詳細設計の入力欄に使う一覧を作る。
// 使い方: node scripts/cfn-schema.mjs <スキーマを展開したフォルダ>
//   スキーマ: https://schema.cloudformation.us-east-1.amazonaws.com/CloudformationSchema.zip
// 出力: src/cfn-schema.json（プロパティの名前・型・選択肢・作り直しになるか、だけ。説明文は入れない）

import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const dir = process.argv[2];
if (!dir) {
  console.error("使い方: node scripts/cfn-schema.mjs <スキーマのフォルダ>");
  process.exit(1);
}

/** エンジン（packages/engine）が出すリソースの種類（scripts/shapes.mjs と同じ）。部品の主なリソースと、付随するリソースの詳細設計に使う。 */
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

const out = {};
for (const type of TYPES) {
  const s = JSON.parse(readFileSync(join(dir, file(type)), "utf8"));
  const skip = new Set(
    [...(s.readOnlyProperties ?? []), ...(s.deprecatedProperties ?? [])].map(last),
  );
  const createOnly = new Set((s.createOnlyProperties ?? []).map(last));
  const required = new Set(s.required ?? []);
  const resolve = (p) => {
    if (p.$ref?.startsWith("#/definitions/")) return { ...s.definitions[last(p.$ref)], ...p };
    return p;
  };
  const props = [];
  for (const [name, raw] of Object.entries(s.properties)) {
    if (skip.has(name)) continue;
    const p = resolve(raw);
    let t = Array.isArray(p.type) ? p.type[0] : p.type;
    if (!t) t = p.properties ? "object" : p.items ? "array" : "string";
    const item = { n: name, t };
    if (p.enum) item.e = p.enum;
    if (createOnly.has(name)) item.c = 1;
    if (required.has(name)) item.r = 1;
    if (typeof p.minimum === "number") item.min = p.minimum;
    if (typeof p.maximum === "number") item.max = p.maximum;
    props.push(item);
  }
  props.sort((a, b) => a.n.localeCompare(b.n));
  out[type] = props;
}
writeFileSync(new URL("../src/cfn-schema.json", import.meta.url), `${JSON.stringify(out)}\n`);
const count = Object.values(out).reduce((a, p) => a + p.length, 0);
console.log(`${TYPES.length} 種類、プロパティ ${count} 個`);
