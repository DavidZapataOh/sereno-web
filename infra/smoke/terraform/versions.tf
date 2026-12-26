terraform {
  required_version = "1.17.1"

  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "6.71.0"
    }
    temporalcloud = {
      source  = "temporalio/temporalcloud"
      version = "1.10.0"
    }
  }
}
