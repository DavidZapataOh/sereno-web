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
    temporalcloud = {
      source  = "temporalio/temporalcloud"
      version = "= 1.10.0"
    }
    sentry = {
      source  = "jianyuan/sentry"
      version = "= 0.15.8"
    }
    vercel = {
      source  = "vercel/vercel"
      version = "= 5.24.1"
    }
  }

  # The account's state bucket, created by bootstrap, is passed at init (see infra/README.md).
  backend "s3" {
    key          = "staging.tfstate"
    region       = "us-east-1"
    encrypt      = true
    use_lockfile = true
  }
}
