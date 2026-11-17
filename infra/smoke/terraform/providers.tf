# Applied with AWS_PROFILE=sereno from the management account; every resource lands in staging.
provider "aws" {
  region = "us-east-1"

  assume_role {
    role_arn = "arn:aws:iam::${var.staging_account_id}:role/OrganizationAccountAccessRole"
  }

  default_tags {
    tags = {
      project   = "sereno"
      env       = "staging"
      component = "smoke"
    }
  }
}
