locals {
  prod = var.env == "prod"
}

# Schema required by the AWS Database Encryption SDK key store:
# https://docs.aws.amazon.com/database-encryption-sdk/latest/devguide/keystores.html
resource "aws_dynamodb_table" "keystore" {
  name                        = "sereno-keystore"
  billing_mode                = "PAY_PER_REQUEST"
  hash_key                    = "branch-key-id"
  range_key                   = "version"
  deletion_protection_enabled = local.prod

  attribute {
    name = "branch-key-id"
    type = "S"
  }

  attribute {
    name = "version"
    type = "S"
  }

  point_in_time_recovery {
    enabled                 = true
    recovery_period_in_days = 35
  }

  server_side_encryption {
    enabled     = true
    kms_key_arn = var.kms_key_arn
  }

  tags = {
    Name      = "sereno-keystore"
    component = "keystore"
  }
}
