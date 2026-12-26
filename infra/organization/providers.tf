# Applied in the management account with AWS_PROFILE=sereno.
provider "aws" {
  region = "us-east-1"

  default_tags {
    tags = {
      project   = "sereno"
      env       = "management"
      component = "organization"
    }
  }
}
