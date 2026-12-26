terraform {
  required_version = "1.17.1"

  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "= 6.71.0"
    }
    cloudflare = {
      source  = "cloudflare/cloudflare"
      version = "= 5.28.1"
    }
  }

  # The account's recovery state bucket, in the recovery region, is passed at init:
  # -backend-config=bucket=sereno-tfstate-recovery-<account_id> -backend-config=region=us-east-2 (infra/README.md).
  backend "s3" {
    key          = "recovery.tfstate"
    encrypt      = true
    use_lockfile = true
  }
}
