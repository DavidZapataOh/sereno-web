terraform {
  required_version = "1.17.1"

  required_providers {
    grafana = {
      source  = "grafana/grafana"
      version = "= 4.53.0"
    }
    # decode_tfvars reads prod's enabled flag.
    terraform = {
      source = "terraform.io/builtin/terraform"
    }
  }

  # The management account's state bucket, passed at init (see infra/README.md). No AWS resources live here.
  backend "s3" {
    key          = "observability.tfstate"
    region       = "us-east-1"
    encrypt      = true
    use_lockfile = true
  }
}
