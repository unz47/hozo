import * as cdk from "aws-cdk-lib";
import type { Construct } from "constructs";
import * as dynamodb from "aws-cdk-lib/aws-dynamodb";
import * as iam from "aws-cdk-lib/aws-iam";
import * as lambda from "aws-cdk-lib/aws-lambda";

export class AppStack extends cdk.Stack {
  constructor(scope: Construct, id: string, props?: cdk.StackProps) {
    super(scope, id, props);

    // DynamoDB
    const table1 = new dynamodb.CfnTable(this, "Table1", {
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
      billingMode: "PAY_PER_REQUEST",
    });
    table1.cfnOptions.deletionPolicy = cdk.CfnDeletionPolicy.RETAIN;
    table1.cfnOptions.updateReplacePolicy = cdk.CfnDeletionPolicy.RETAIN;

    // Lambda の実行ロール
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

    // Lambda
    const function1 = new lambda.CfnFunction(this, "Function1", {
      runtime: "nodejs22.x",
      handler: "index.handler",
      memorySize: 128,
      timeout: 3,
      role: function1Role.attrArn,
      code: {
        zipFile: "exports.handler = async () => ({ statusCode: 200 });\n",
      },
      environment: {
        variables: {
          TABLE_NAME: table1.ref,
        },
      },
    });

    // Lambda → DynamoDB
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
  }
}

const app = new cdk.App();
new AppStack(app, "AppStack");
