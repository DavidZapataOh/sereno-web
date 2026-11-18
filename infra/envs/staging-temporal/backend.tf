terraform {
  required_version = "1.17.1"

  required_providers {
    temporalcloud = {
      source  = "temporalio/temporalcloud"
      version = "= 1.10.0"
    }
  }

  # The staging account's state bucket, created by bootstrap, is passed at init (see infra/README.md).
  backend "s3" {
    key          = "staging-temporal.tfstate"
    region       = "us-east-1"
    encrypt      = true
    use_lockfile = true
  }
}
