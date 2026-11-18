mock_provider "aws" {
  mock_data "aws_caller_identity" {
    defaults = {
      account_id = "222222222222"
    }
  }

  # Under a path, a role's ARN carries the path, which an ARN built from the name would miss.
  mock_data "aws_iam_role" {
    defaults = {
      arn = "arn:aws:iam::222222222222:role/operators/break-glass"
    }
  }
}

mock_provider "aws" {
  alias = "recovery"
}

mock_provider "cloudflare" {}

mock_provider "temporalcloud" {}

mock_provider "sentry" {}

mock_provider "vercel" {}

override_data {
  target = data.terraform_remote_state.bootstrap
  values = {
    outputs = {
      artifacts_bucket_name       = "sereno-artifacts-222222222222"
      temporal_rotator_secret_arn = "arn:aws:secretsmanager:us-east-1:222222222222:secret:sereno/prod/temporal/rotator-api-key-AbCdEf"
    }
  }
}

variables {
  cloudflare_zone_id = "0123456789abcdef0123456789abcdef"
  vercel_team_id     = "team_0123456789abcdefghijklmn"
  vercel_project_id  = "prj_0123456789abcdefghijklmnopqr"
}

# CI plans disabled prod without building the rotation function, so nothing may read its zip.
run "disabled_needs_no_role_and_no_zip" {
  command = plan

  variables {
    enabled = false
  }

  assert {
    condition     = length(data.aws_iam_role.break_glass) == 0
    error_message = "Disabled prod creates no keys, so it reads no break-glass role."
  }
}

run "enabled_reads_the_break_glass_role" {
  command = plan

  variables {
    enabled = true
  }

  # The module's own tests cover what it creates; this run checks what the root hands it.
  override_module {
    target = module.platform
    outputs = {
      contract    = {}
      api_url     = null
      sentry_dsns = {}
    }
  }

  assert {
    condition     = length(data.aws_iam_role.break_glass) == 1 && data.aws_iam_role.break_glass[0].name == "break-glass"
    error_message = "Enabled prod reads the break-glass role, so the plan fails until the role exists."
  }

  assert {
    condition     = local.break_glass_role_arn == data.aws_iam_role.break_glass[0].arn
    error_message = "The keys' deny names the role that was read, not an ARN built by hand."
  }
}
