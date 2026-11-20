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

  # Bucket and region are passed at init: the account's state bucket while its region answers, and a bucket in
  # the recovery region when it does not (see infra/README.md).
  backend "s3" {
    key          = "recovery.tfstate"
    encrypt      = true
    use_lockfile = true
  }
}
