provider "aws" {
  region = "us-east-1"

  dynamic "assume_role" {
    for_each = var.assume_role_arn == null ? [] : [var.assume_role_arn]

    content {
      role_arn = assume_role.value
    }
  }

  default_tags {
    tags = {
      project   = "sereno"
      env       = var.env
      component = "bootstrap"
    }
  }

  # The operator tags manual secrets with their expiry outside Terraform.
  ignore_tags {
    keys = ["expires-at"]
  }
}
