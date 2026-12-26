terraform {
  required_version = "1.17.1"

  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "= 6.71.0"
    }
  }

  # The bucket is per account and is created by this configuration, so it is passed at init:
  # terraform init -backend-config=bucket=sereno-tfstate-<account_id> (see infra/README.md).
  backend "s3" {
    key          = "bootstrap.tfstate"
    region       = "us-east-1"
    encrypt      = true
    use_lockfile = true
  }
}
