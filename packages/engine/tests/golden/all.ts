import * as cdk from "aws-cdk-lib";
import type { Construct } from "constructs";
import * as dynamodb from "aws-cdk-lib/aws-dynamodb";
import * as ec2 from "aws-cdk-lib/aws-ec2";
import * as iam from "aws-cdk-lib/aws-iam";
import * as lambda from "aws-cdk-lib/aws-lambda";
import * as s3 from "aws-cdk-lib/aws-s3";
import * as sqs from "aws-cdk-lib/aws-sqs";

export class AppStack extends cdk.Stack {
  constructor(scope: Construct, id: string, props?: cdk.StackProps) {
    super(scope, id, props);

    // デプロイのときに渡す値
    const function3CodeBucket = new cdk.CfnParameter(this, "Function3CodeBucket", {
      type: "String",
    });
    const function3CodeKey = new cdk.CfnParameter(this, "Function3CodeKey", {
      type: "String",
    });

    // VPC
    const vpc1 = new ec2.CfnVPC(this, "Vpc1", {
      cidrBlock: "10.0.0.0/16",
      enableDnsSupport: true,
      enableDnsHostnames: true,
    });

    // orders
    const table1 = new dynamodb.CfnTable(this, "Table1", {
      attributeDefinitions: [
        {
          attributeName: "orderId",
          attributeType: "S",
        },
      ],
      keySchema: [
        {
          attributeName: "orderId",
          keyType: "HASH",
        },
      ],
      billingMode: "PAY_PER_REQUEST",
      streamSpecification: {
        streamViewType: "NEW_AND_OLD_IMAGES",
      },
    });
    table1.cfnOptions.deletionPolicy = cdk.CfnDeletionPolicy.RETAIN;
    table1.cfnOptions.updateReplacePolicy = cdk.CfnDeletionPolicy.RETAIN;

    // DynamoDB
    const table2 = new dynamodb.CfnTable(this, "Table2", {
      attributeDefinitions: [
        {
          attributeName: "id",
          attributeType: "S",
        },
      ],
      keySchema: [
        {
          attributeName: "id",
          keyType: "HASH",
        },
      ],
      billingMode: "PROVISIONED",
      provisionedThroughput: {
        readCapacityUnits: 5,
        writeCapacityUnits: 5,
      },
    });
    table2.cfnOptions.deletionPolicy = cdk.CfnDeletionPolicy.RETAIN;
    table2.cfnOptions.updateReplacePolicy = cdk.CfnDeletionPolicy.RETAIN;

    // SQS
    const queue1 = new sqs.CfnQueue(this, "Queue1", {
      visibilityTimeout: 60,
    });

    // 通知
    const queue2 = new sqs.CfnQueue(this, "Queue2", {
      visibilityTimeout: 30,
    });

    // 注文 の実行ロール
    const function1Role = new iam.CfnRole(this, "Function1Role", {
      assumeRolePolicyDocument: {
        Version: "2012-10-17",
        Statement: [
          {
            Effect: "Allow",
            Principal: {
              Service: "lambda.amazonaws.com",
            },
            Action: "sts:AssumeRole",
          },
        ],
      },
      managedPolicyArns: [
        `arn:${cdk.Aws.PARTITION}:iam::aws:policy/service-role/AWSLambdaBasicExecutionRole`,
      ],
    });

    // 集計 の実行ロール
    const function2Role = new iam.CfnRole(this, "Function2Role", {
      assumeRolePolicyDocument: {
        Version: "2012-10-17",
        Statement: [
          {
            Effect: "Allow",
            Principal: {
              Service: "lambda.amazonaws.com",
            },
            Action: "sts:AssumeRole",
          },
        ],
      },
      managedPolicyArns: [
        `arn:${cdk.Aws.PARTITION}:iam::aws:policy/service-role/AWSLambdaBasicExecutionRole`,
      ],
    });

    // 集計
    const function2 = new lambda.CfnFunction(this, "Function2", {
      runtime: "python3.13",
      handler: "index.handler",
      memorySize: 128,
      timeout: 3,
      role: function2Role.attrArn,
      code: {
        zipFile: [
          "def handler(event, context):",
          "    return {\"statusCode\": 200}",
        ].join("\n") + "\n",
      },
    });

    // 注文
    const function1 = new lambda.CfnFunction(this, "Function1", {
      runtime: "nodejs22.x",
      handler: "index.handler",
      memorySize: 256,
      timeout: 60,
      role: function1Role.attrArn,
      code: {
        zipFile: "exports.handler = async () => ({ statusCode: 200 });\n",
      },
      environment: {
        variables: {
          TABLE_NAME_TABLE1: table1.ref,
          TABLE_NAME_TABLE2: table2.ref,
          QUEUE_URL: queue1.ref,
          FUNCTION_NAME: function2.ref,
        },
      },
    });

    // 変換 の実行ロール
    const function3Role = new iam.CfnRole(this, "Function3Role", {
      assumeRolePolicyDocument: {
        Version: "2012-10-17",
        Statement: [
          {
            Effect: "Allow",
            Principal: {
              Service: "lambda.amazonaws.com",
            },
            Action: "sts:AssumeRole",
          },
        ],
      },
      managedPolicyArns: [
        `arn:${cdk.Aws.PARTITION}:iam::aws:policy/service-role/AWSLambdaBasicExecutionRole`,
      ],
    });

    // 変換
    const function3 = new lambda.CfnFunction(this, "Function3", {
      runtime: "java21",
      handler: "example.Handler::handleRequest",
      memorySize: 128,
      timeout: 3,
      role: function3Role.attrArn,
      code: {
        s3Bucket: function3CodeBucket.valueAsString,
        s3Key: function3CodeKey.valueAsString,
      },
    });

    // 注文 → orders
    const function1ToTable1Policy = new iam.CfnPolicy(this, "Function1ToTable1Policy", {
      policyName: "Function1ToTable1",
      roles: [function1Role.ref],
      policyDocument: {
        Version: "2012-10-17",
        Statement: [
          {
            Effect: "Allow",
            Action: [
              "dynamodb:GetItem",
              "dynamodb:BatchGetItem",
              "dynamodb:Query",
              "dynamodb:Scan",
              "dynamodb:PutItem",
              "dynamodb:UpdateItem",
              "dynamodb:DeleteItem",
              "dynamodb:BatchWriteItem",
            ],
            Resource: [table1.attrArn, `${table1.attrArn}/index/*`],
          },
        ],
      },
    });

    // 注文 → DynamoDB
    const function1ToTable2Policy = new iam.CfnPolicy(this, "Function1ToTable2Policy", {
      policyName: "Function1ToTable2",
      roles: [function1Role.ref],
      policyDocument: {
        Version: "2012-10-17",
        Statement: [
          {
            Effect: "Allow",
            Action: [
              "dynamodb:GetItem",
              "dynamodb:BatchGetItem",
              "dynamodb:Query",
              "dynamodb:Scan",
            ],
            Resource: [table2.attrArn, `${table2.attrArn}/index/*`],
          },
        ],
      },
    });

    // 注文 → SQS
    const function1ToQueue1Policy = new iam.CfnPolicy(this, "Function1ToQueue1Policy", {
      policyName: "Function1ToQueue1",
      roles: [function1Role.ref],
      policyDocument: {
        Version: "2012-10-17",
        Statement: [
          {
            Effect: "Allow",
            Action: "sqs:SendMessage",
            Resource: queue1.attrArn,
          },
        ],
      },
    });

    // 注文 → 集計
    const function1ToFunction2Policy = new iam.CfnPolicy(this, "Function1ToFunction2Policy", {
      policyName: "Function1ToFunction2",
      roles: [function1Role.ref],
      policyDocument: {
        Version: "2012-10-17",
        Statement: [
          {
            Effect: "Allow",
            Action: "lambda:InvokeFunction",
            Resource: function2.attrArn,
          },
        ],
      },
    });

    // SQS → 注文
    const queue1ToFunction1Policy = new iam.CfnPolicy(this, "Queue1ToFunction1Policy", {
      policyName: "Queue1ToFunction1",
      roles: [function1Role.ref],
      policyDocument: {
        Version: "2012-10-17",
        Statement: [
          {
            Effect: "Allow",
            Action: ["sqs:ReceiveMessage", "sqs:DeleteMessage", "sqs:GetQueueAttributes"],
            Resource: queue1.attrArn,
          },
        ],
      },
    });

    // orders → 集計
    const table1ToFunction2Policy = new iam.CfnPolicy(this, "Table1ToFunction2Policy", {
      policyName: "Table1ToFunction2",
      roles: [function2Role.ref],
      policyDocument: {
        Version: "2012-10-17",
        Statement: [
          {
            Effect: "Allow",
            Action: ["dynamodb:GetRecords", "dynamodb:GetShardIterator", "dynamodb:DescribeStream"],
            Resource: table1.attrStreamArn,
          },
          {
            Effect: "Allow",
            Action: "dynamodb:ListStreams",
            Resource: "*",
          },
        ],
      },
    });

    // S3 → 注文
    const bucket1ToFunction1Permission = new lambda.CfnPermission(this, "Bucket1ToFunction1Permission", {
      action: "lambda:InvokeFunction",
      functionName: function1.attrArn,
      principal: "s3.amazonaws.com",
      sourceAccount: cdk.Aws.ACCOUNT_ID,
    });

    // S3
    const bucket1 = new s3.CfnBucket(this, "Bucket1", {
      publicAccessBlockConfiguration: {
        blockPublicAcls: true,
        blockPublicPolicy: true,
        ignorePublicAcls: true,
        restrictPublicBuckets: true,
      },
      bucketEncryption: {
        serverSideEncryptionConfiguration: [
          {
            serverSideEncryptionByDefault: {
              sseAlgorithm: "AES256",
            },
          },
        ],
      },
      versioningConfiguration: {
        status: "Enabled",
      },
      notificationConfiguration: {
        lambdaConfigurations: [
          {
            event: "s3:ObjectCreated:*",
            function: function1.attrArn,
          },
        ],
      },
    });
    bucket1.addDependency(bucket1ToFunction1Permission);
    bucket1.cfnOptions.deletionPolicy = cdk.CfnDeletionPolicy.RETAIN;
    bucket1.cfnOptions.updateReplacePolicy = cdk.CfnDeletionPolicy.RETAIN;

    // 注文 → S3
    const function1ToBucket1Policy = new iam.CfnPolicy(this, "Function1ToBucket1Policy", {
      policyName: "Function1ToBucket1",
      roles: [function1Role.ref],
      policyDocument: {
        Version: "2012-10-17",
        Statement: [
          {
            Effect: "Allow",
            Action: ["s3:PutObject", "s3:DeleteObject"],
            Resource: `${bucket1.attrArn}/*`,
          },
        ],
      },
    });

    // 集計 → 注文
    const function2ToFunction1Policy = new iam.CfnPolicy(this, "Function2ToFunction1Policy", {
      policyName: "Function2ToFunction1",
      roles: [function2Role.ref],
      policyDocument: {
        Version: "2012-10-17",
        Statement: [
          {
            Effect: "Allow",
            Action: "lambda:InvokeFunction",
            Resource: function1.attrArn,
          },
        ],
      },
    });

    // SQS → 注文
    const queue1ToFunction1Mapping = new lambda.CfnEventSourceMapping(this, "Queue1ToFunction1Mapping", {
      eventSourceArn: queue1.attrArn,
      functionName: function1.ref,
    });
    queue1ToFunction1Mapping.addDependency(queue1ToFunction1Policy);

    // orders → 集計
    const table1ToFunction2Mapping = new lambda.CfnEventSourceMapping(this, "Table1ToFunction2Mapping", {
      eventSourceArn: table1.attrStreamArn,
      functionName: function2.ref,
      startingPosition: "LATEST",
    });
    table1ToFunction2Mapping.addDependency(table1ToFunction2Policy);
  }
}

const app = new cdk.App();
new AppStack(app, "AppStack");
