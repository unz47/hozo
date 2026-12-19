terraform {
  required_providers {
    awscc = {
      source  = "hashicorp/awscc"
      version = "~> 1.0"
    }
    aws = {
      source  = "hashicorp/aws"
      version = "~> 6.0"
    }
  }
}

provider "awscc" {
  region = var.region
}

provider "aws" {
  region = var.region
}

variable "region" {
  type    = string
  default = "ap-northeast-1"
}

data "aws_partition" "current" {}

# ── 部品 ──

# Lambda
resource "awscc_lambda_function" "function1" {
  runtime     = "nodejs22.x"
  handler     = "index.handler"
  memory_size = 128
  timeout     = 3
  role        = awscc_iam_role.function1_role.arn
  code = {
    zip_file = <<-EOT
      exports.handler = async () => ({ statusCode: 200 });
    EOT
  }
  environment = {
    variables = {
      TABLE_NAME = awscc_dynamodb_table.table1.table_name
    }
  }
}

# DynamoDB
resource "awscc_dynamodb_table" "table1" {
  attribute_definitions = [
    {
      attribute_name = "id"
      attribute_type = "S"
    },
  ]
  key_schema = jsonencode([
    {
      AttributeName = "id"
      KeyType       = "HASH"
    },
  ])
  billing_mode = "PAY_PER_REQUEST"

  # データを守る：消す計画は Terraform が止める。ただし、このブロックごと消すと実物も消える（残すなら removed ブロック）
  lifecycle {
    prevent_destroy = true
  }
}

# ── 権限 ──

# Lambda の実行ロール
resource "awscc_iam_role" "function1_role" {
  assume_role_policy_document = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Effect = "Allow"
        Principal = {
          Service = "lambda.amazonaws.com"
        }
        Action = "sts:AssumeRole"
      },
    ]
  })
  managed_policy_arns = [
    "arn:${data.aws_partition.current.partition}:iam::aws:policy/service-role/AWSLambdaBasicExecutionRole",
  ]
}

# Lambda → DynamoDB
resource "awscc_iam_role_policy" "function1_to_table1_policy" {
  role_name   = awscc_iam_role.function1_role.role_name
  policy_name = "Function1ToTable1"
  policy_document = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Effect = "Allow"
        Action = [
          "dynamodb:GetItem",
          "dynamodb:BatchGetItem",
          "dynamodb:Query",
          "dynamodb:Scan",
          "dynamodb:PutItem",
          "dynamodb:UpdateItem",
          "dynamodb:DeleteItem",
          "dynamodb:BatchWriteItem",
        ]
        Resource = [awscc_dynamodb_table.table1.arn, "${awscc_dynamodb_table.table1.arn}/index/*"]
      },
    ]
  })
}
