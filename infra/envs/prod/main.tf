variable "assume_role_arn" {
  description = "OrganizationAccountAccessRole of the prod account, assumed from the management account. Null in CI, where the OIDC role is already in the account."
  type        = string
  default     = null

  validation {
    condition     = var.assume_role_arn == null || can(regex("^arn:aws:iam::[0-9]{12}:role/OrganizationAccountAccessRole$", var.assume_role_arn))
    error_message = "assume_role_arn must be a member account's OrganizationAccountAccessRole."
  }
}

variable "enabled" {
  description = "Create prod's infrastructure. Stays false until real users need prod."
  type        = bool
}

variable "cidr" {
  description = "VPC CIDR block."
  type        = string
}

variable "cloudflare_zone_id" {
  description = "Cloudflare zone id of sereno.finance (TF_VAR_cloudflare_zone_id)."
  type        = string
}

variable "vercel_team_id" {
  description = "Vercel team of the web project (TF_VAR_vercel_team_id)."
  type        = string
}

variable "vercel_project_id" {
  description = "Vercel project of the web (TF_VAR_vercel_project_id)."
  type        = string
}

variable "sentry_organization" {
  description = "Slug of the Sentry organization."
  type        = string
}

variable "sentry_team" {
  description = "Slug of the Sentry team that owns the projects."
  type        = string
}

variable "grafana_otlp_endpoint" {
  description = "OTLP endpoint of the Grafana Cloud stack the Collector exports to."
  type        = string
}

variable "grafana_instance_id" {
  description = "Instance id of the Grafana Cloud stack."
  type        = string
}

variable "grafana_url" {
  description = "URL of the Grafana Cloud stack, whose alert rules the host's API canary reads."
  type        = string
}

locals {
  env        = "prod"
  account_id = data.aws_caller_identity.current.account_id

  # Every root of the account keeps its state in the bucket bootstrap created.
  state = merge(
    { bucket = "sereno-tfstate-${local.account_id}", region = "us-east-1" },
    var.assume_role_arn == null ? {} : { assume_role = { role_arn = var.assume_role_arn } },
  )

  break_glass_role_arn = var.enabled ? data.aws_iam_role.break_glass[0].arn : "arn:aws:iam::${local.account_id}:role/break-glass"
}

# Credentials come from AWS_PROFILE=sereno plus assume_role locally, and from the OIDC role in CI.
# The other providers read CLOUDFLARE_API_TOKEN, TEMPORAL_CLOUD_API_KEY, SENTRY_AUTH_TOKEN and VERCEL_API_TOKEN.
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
      project = "sereno"
      env     = local.env
    }
  }

  # Written out of band: the operator tags manual secrets with their expiry, and staging's session tooling tags the host.
  ignore_tags {
    keys = ["expires-at", "sereno:expires-at"]
  }
}

provider "aws" {
  alias  = "recovery"
  region = "us-east-2"

  dynamic "assume_role" {
    for_each = var.assume_role_arn == null ? [] : [var.assume_role_arn]

    content {
      role_arn = assume_role.value
    }
  }

  default_tags {
    tags = {
      project = "sereno"
      env     = local.env
    }
  }

  ignore_tags {
    keys = ["expires-at", "sereno:expires-at"]
  }
}

provider "cloudflare" {}

provider "temporalcloud" {}

provider "sentry" {}

# The team is set on each resource: the team-scoped token cannot read the team object the provider's team setting looks up.
provider "vercel" {}

data "aws_caller_identity" "current" {}

# Prod's keys deny every principal but this role, so it must exist before they do: while it does not,
# reading it fails the plan instead of creating keys nobody can manage.
data "aws_iam_role" "break_glass" {
  count = var.enabled ? 1 : 0

  name = "break-glass"
}

data "terraform_remote_state" "bootstrap" {
  backend = "s3"
  config  = merge(local.state, { key = "bootstrap.tfstate" })
}

module "platform" {
  source = "../../modules/platform"

  providers = {
    aws           = aws
    aws.recovery  = aws.recovery
    cloudflare    = cloudflare
    temporalcloud = temporalcloud
    sentry        = sentry
    vercel        = vercel
  }

  env                         = local.env
  enabled                     = var.enabled
  cidr                        = var.cidr
  break_glass_role_arn        = local.break_glass_role_arn
  cloudflare_zone_id          = var.cloudflare_zone_id
  vercel_team_id              = var.vercel_team_id
  vercel_project_id           = var.vercel_project_id
  sentry_organization         = var.sentry_organization
  sentry_team                 = var.sentry_team
  grafana_otlp_endpoint       = var.grafana_otlp_endpoint
  grafana_instance_id         = var.grafana_instance_id
  grafana_url                 = var.grafana_url
  rotation_lambda_zip         = "${path.root}/../../../target/lambda/secret-rotation/bootstrap.zip"
  artifacts_bucket_name       = data.terraform_remote_state.bootstrap.outputs.artifacts_bucket_name
  temporal_rotator_secret_arn = data.terraform_remote_state.bootstrap.outputs.temporal_rotator_secret_arn
}

output "contract" {
  description = "Value of each SSM contract parameter, by key under /sereno/prod/; empty while disabled."
  value       = module.platform.contract
}

output "api_url" {
  description = "Public URL of the prod API; null while disabled."
  value       = module.platform.api_url
}

output "sentry_dsns" {
  description = "Public DSN of each Sentry project; staging receives them as TF_VAR_sentry_dsns."
  value       = module.platform.sentry_dsns
}
