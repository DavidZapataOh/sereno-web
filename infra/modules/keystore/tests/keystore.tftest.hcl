mock_provider "aws" {}

variables {
  env         = "staging"
  kms_key_arn = "arn:aws:kms:us-east-1:111111111111:key/0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0"
}

run "schema_matches_key_store_docs" {
  command = plan

  assert {
    condition = (
      aws_dynamodb_table.keystore.hash_key == "branch-key-id"
      && aws_dynamodb_table.keystore.range_key == "version"
      && aws_dynamodb_table.keystore.billing_mode == "PAY_PER_REQUEST"
      && length(aws_dynamodb_table.keystore.attribute) == 2
      && alltrue([for a in aws_dynamodb_table.keystore.attribute : a.type == "S"])
    )
    error_message = "The table must have string keys branch-key-id and version, billed on demand."
  }
}

run "pitr_35_days" {
  command = plan

  assert {
    condition     = one(aws_dynamodb_table.keystore.point_in_time_recovery).enabled && one(aws_dynamodb_table.keystore.point_in_time_recovery).recovery_period_in_days == 35
    error_message = "Point-in-time recovery must be on for 35 days."
  }
}

run "encrypted_with_keystore_key" {
  command = plan

  assert {
    condition     = one(aws_dynamodb_table.keystore.server_side_encryption).enabled && one(aws_dynamodb_table.keystore.server_side_encryption).kms_key_arn == var.kms_key_arn
    error_message = "The table must be encrypted with the keystore key."
  }
}

run "prod_deletion_protected" {
  command = plan

  variables {
    env = "prod"
  }

  assert {
    condition     = aws_dynamodb_table.keystore.deletion_protection_enabled
    error_message = "Prod must have deletion protection."
  }
}

run "staging_deletable" {
  command = plan

  assert {
    condition     = !aws_dynamodb_table.keystore.deletion_protection_enabled
    error_message = "Staging must be deletable."
  }
}

run "named_sereno_keystore" {
  command = plan

  assert {
    condition     = aws_dynamodb_table.keystore.name == "sereno-keystore"
    error_message = "The table must be named sereno-keystore."
  }
}
