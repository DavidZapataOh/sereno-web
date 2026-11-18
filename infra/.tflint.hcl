plugin "terraform" {
  enabled = true
  preset  = "recommended"
}

plugin "aws" {
  enabled = true
  version = "0.50.0"
  source  = "github.com/terraform-linters/tflint-ruleset-aws"
}

# project and env come from the provider's default_tags in each root.
rule "aws_resource_missing_tags" {
  enabled = true
  tags    = ["component"]
}
