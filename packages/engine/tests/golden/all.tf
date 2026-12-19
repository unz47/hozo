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

variable "function3_code_bucket" {
  type = string
}

variable "function3_code_key" {
  type = string
}

data "aws_caller_identity" "current" {}

data "aws_partition" "current" {}

# ── 部品 ──

# VPC
resource "awscc_ec2_vpc" "vpc1" {
  cidr_block           = "10.0.0.0/16"
  enable_dns_support   = true
  enable_dns_hostnames = true
}

# 注文
resource "awscc_lambda_function" "function1" {
  runtime     = "nodejs22.x"
  handler     = "index.handler"
  memory_size = 256
  timeout     = 60
  role        = awscc_iam_role.function1_role.arn
  code = {
    zip_file = <<-EOT
      exports.handler = async () => ({ statusCode: 200 });
    EOT
  }
  environment = {
    variables = {
      TABLE_NAME_TABLE1 = awscc_dynamodb_table.table1.table_name
      TABLE_NAME_TABLE2 = awscc_dynamodb_table.table2.table_name
      QUEUE_URL         = awscc_sqs_queue.queue1.queue_url
      FUNCTION_NAME     = awscc_lambda_function.function2.function_name
    }
  }
}

# 集計
resource "awscc_lambda_function" "function2" {
  runtime     = "python3.13"
  handler     = "index.handler"
  memory_size = 128
  timeout     = 3
  role        = awscc_iam_role.function2_role.arn
  code = {
    zip_file = <<-EOT
      def handler(event, context):
          return {"statusCode": 200}
    EOT
  }
}

# 変換
resource "awscc_lambda_function" "function3" {
  runtime     = "java21"
  handler     = "example.Handler::handleRequest"
  memory_size = 128
  timeout     = 3
  role        = awscc_iam_role.function3_role.arn
  code = {
    s3_bucket = var.function3_code_bucket
    s3_key    = var.function3_code_key
  }
}

# orders
resource "awscc_dynamodb_table" "table1" {
  attribute_definitions = [
    {
      attribute_name = "orderId"
      attribute_type = "S"
    },
  ]
  key_schema = jsonencode([
    {
      AttributeName = "orderId"
      KeyType       = "HASH"
    },
  ])
  billing_mode = "PAY_PER_REQUEST"
  stream_specification = {
    stream_view_type = "NEW_AND_OLD_IMAGES"
  }

  # データを守る：消す計画は Terraform が止める。ただし、このブロックごと消すと実物も消える（残すなら removed ブロック）
  lifecycle {
    prevent_destroy = true
  }
}

# DynamoDB
resource "awscc_dynamodb_table" "table2" {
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
  billing_mode = "PROVISIONED"
  provisioned_throughput = {
    read_capacity_units  = 5
    write_capacity_units = 5
  }

  # データを守る：消す計画は Terraform が止める。ただし、このブロックごと消すと実物も消える（残すなら removed ブロック）
  lifecycle {
    prevent_destroy = true
  }
}

# S3
resource "awscc_s3_bucket" "bucket1" {
  public_access_block_configuration = {
    block_public_acls       = true
    block_public_policy     = true
    ignore_public_acls      = true
    restrict_public_buckets = true
  }
  bucket_encryption = {
    server_side_encryption_configuration = [
      {
        server_side_encryption_by_default = {
          sse_algorithm = "AES256"
        }
      },
    ]
  }
  versioning_configuration = {
    status = "Enabled"
  }
  notification_configuration = {
    lambda_configurations = [
      {
        event    = "s3:ObjectCreated:*"
        function = awscc_lambda_function.function1.arn
      },
    ]
  }

  depends_on = [awscc_lambda_permission.bucket1_to_function1_permission]

  # データを守る：消す計画は Terraform が止める。ただし、このブロックごと消すと実物も消える（残すなら removed ブロック）
  lifecycle {
    prevent_destroy = true
  }
}

# SQS
resource "awscc_sqs_queue" "queue1" {
  visibility_timeout = 60
}

# 通知
resource "awscc_sqs_queue" "queue2" {
  visibility_timeout = 30
}

# ── 権限 ──

# 注文 の実行ロール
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

# 集計 の実行ロール
resource "awscc_iam_role" "function2_role" {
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

# 変換 の実行ロール
resource "awscc_iam_role" "function3_role" {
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

# 注文 → orders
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

# 注文 → DynamoDB
resource "awscc_iam_role_policy" "function1_to_table2_policy" {
  role_name   = awscc_iam_role.function1_role.role_name
  policy_name = "Function1ToTable2"
  policy_document = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Effect   = "Allow"
        Action   = ["dynamodb:GetItem", "dynamodb:BatchGetItem", "dynamodb:Query", "dynamodb:Scan"]
        Resource = [awscc_dynamodb_table.table2.arn, "${awscc_dynamodb_table.table2.arn}/index/*"]
      },
    ]
  })
}

# 注文 → S3
resource "awscc_iam_role_policy" "function1_to_bucket1_policy" {
  role_name   = awscc_iam_role.function1_role.role_name
  policy_name = "Function1ToBucket1"
  policy_document = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Effect   = "Allow"
        Action   = ["s3:PutObject", "s3:DeleteObject"]
        Resource = "${awscc_s3_bucket.bucket1.arn}/*"
      },
    ]
  })
}

# 注文 → SQS
resource "awscc_iam_role_policy" "function1_to_queue1_policy" {
  role_name   = awscc_iam_role.function1_role.role_name
  policy_name = "Function1ToQueue1"
  policy_document = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Effect   = "Allow"
        Action   = "sqs:SendMessage"
        Resource = awscc_sqs_queue.queue1.arn
      },
    ]
  })
}

# 注文 → 集計
resource "awscc_iam_role_policy" "function1_to_function2_policy" {
  role_name   = awscc_iam_role.function1_role.role_name
  policy_name = "Function1ToFunction2"
  policy_document = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Effect   = "Allow"
        Action   = "lambda:InvokeFunction"
        Resource = awscc_lambda_function.function2.arn
      },
    ]
  })
}

# SQS → 注文
resource "awscc_iam_role_policy" "queue1_to_function1_policy" {
  role_name   = awscc_iam_role.function1_role.role_name
  policy_name = "Queue1ToFunction1"
  policy_document = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Effect   = "Allow"
        Action   = ["sqs:ReceiveMessage", "sqs:DeleteMessage", "sqs:GetQueueAttributes"]
        Resource = awscc_sqs_queue.queue1.arn
      },
    ]
  })
}

# orders → 集計
resource "awscc_iam_role_policy" "table1_to_function2_policy" {
  role_name   = awscc_iam_role.function2_role.role_name
  policy_name = "Table1ToFunction2"
  policy_document = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Effect   = "Allow"
        Action   = ["dynamodb:GetRecords", "dynamodb:GetShardIterator", "dynamodb:DescribeStream"]
        Resource = awscc_dynamodb_table.table1.stream_arn
      },
      {
        Effect   = "Allow"
        Action   = "dynamodb:ListStreams"
        Resource = "*"
      },
    ]
  })
}

# S3 → 注文
resource "awscc_lambda_permission" "bucket1_to_function1_permission" {
  action         = "lambda:InvokeFunction"
  function_name  = awscc_lambda_function.function1.arn
  principal      = "s3.amazonaws.com"
  source_account = data.aws_caller_identity.current.account_id
}

# 集計 → 注文
resource "awscc_iam_role_policy" "function2_to_function1_policy" {
  role_name   = awscc_iam_role.function2_role.role_name
  policy_name = "Function2ToFunction1"
  policy_document = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Effect   = "Allow"
        Action   = "lambda:InvokeFunction"
        Resource = awscc_lambda_function.function1.arn
      },
    ]
  })
}

# ── 配線 ──

# SQS → 注文
resource "awscc_lambda_event_source_mapping" "queue1_to_function1_mapping" {
  event_source_arn = awscc_sqs_queue.queue1.arn
  function_name    = awscc_lambda_function.function1.function_name

  depends_on = [awscc_iam_role_policy.queue1_to_function1_policy]
}

# orders → 集計
resource "awscc_lambda_event_source_mapping" "table1_to_function2_mapping" {
  event_source_arn  = awscc_dynamodb_table.table1.stream_arn
  function_name     = awscc_lambda_function.function2.function_name
  starting_position = "LATEST"

  depends_on = [awscc_iam_role_policy.table1_to_function2_policy]
}
