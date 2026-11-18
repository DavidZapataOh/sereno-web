# Secrets that never reach the Terraform state; CKV_SERENO_1 must pass every resource here.
terraform {
  required_version = "1.17.1"

  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "6.71.0"
    }
  }
}

variable "value" {
  description = "A secret value, write-only so it is never stored."
  type        = string
  ephemeral   = true
}

resource "aws_secretsmanager_secret" "this" {
  name = "fixture"

  tags = {
    component = "fixture"
  }
}

resource "aws_secretsmanager_secret_version" "write_only" {
  secret_id                = aws_secretsmanager_secret.this.id
  secret_string_wo         = var.value
  secret_string_wo_version = 1
}
