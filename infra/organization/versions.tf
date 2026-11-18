terraform {
  required_version = "1.17.1"

  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "6.71.0"
    }
  }

  # State bucket of the management account, created by bootstrap:
  # terraform init -backend-config=bucket=sereno-tfstate-<management_account_id> (see infra/README.md).
  backend "s3" {
    key          = "organization.tfstate"
    region       = "us-east-1"
    encrypt      = true
    use_lockfile = true
  }
}
