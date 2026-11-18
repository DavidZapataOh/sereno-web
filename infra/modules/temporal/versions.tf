terraform {
  required_version = "1.17.1"

  required_providers {
    temporalcloud = {
      source  = "temporalio/temporalcloud"
      version = "= 1.10.0"
    }
  }
}
