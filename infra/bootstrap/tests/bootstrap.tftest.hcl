# Each run sets env itself, so the file passes under any of the three tfvars.
mock_provider "aws" {
  override_during = plan

  mock_data "aws_caller_identity" {
    defaults = {
      account_id = "111111111111"
      arn        = "arn:aws:iam::111111111111:user/founder"
    }
  }

  mock_data "aws_iam_session_context" {
    defaults = {
      issuer_arn = "arn:aws:iam::111111111111:user/founder"
    }
  }

  mock_data "aws_region" {
    defaults = {
      region = "us-east-1"
    }
  }

  mock_resource "aws_iam_openid_connect_provider" {
    defaults = {
      arn = "arn:aws:iam::111111111111:oidc-provider/token.actions.githubusercontent.com"
    }
  }

  mock_resource "aws_iam_role" {
    defaults = {
      arn = "arn:aws:iam::111111111111:role/mock"
    }
  }

  mock_resource "aws_kms_key" {
    defaults = {
      arn    = "arn:aws:kms:us-east-1:111111111111:key/1234abcd-12ab-34cd-56ef-1234567890ab"
      key_id = "1234abcd-12ab-34cd-56ef-1234567890ab"
    }
  }

  mock_resource "aws_secretsmanager_secret" {
    defaults = {
      arn = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/prod/temporal/rotator-api-key-AbCdEf"
    }
  }
}

run "state_bucket_hardened" {
  command = plan

  variables {
    env = "prod"
  }

  assert {
    condition     = aws_s3_bucket.this["tfstate"].bucket == "sereno-tfstate-111111111111" && !aws_s3_bucket.this["tfstate"].force_destroy
    error_message = "The state bucket is sereno-tfstate-<account_id> and is never force-destroyed."
  }

  assert {
    condition     = aws_s3_bucket_versioning.this["tfstate"].versioning_configuration[0].status == "Enabled"
    error_message = "The state bucket keeps every version of the state."
  }

  assert {
    condition = alltrue([
      for r in aws_s3_bucket_server_side_encryption_configuration.this["tfstate"].rule :
      alltrue([for d in r.apply_server_side_encryption_by_default : d.sse_algorithm == "AES256"])
    ])
    error_message = "The state is encrypted at rest with SSE-S3."
  }

  assert {
    condition = (
      aws_s3_bucket_public_access_block.this["tfstate"].block_public_acls && aws_s3_bucket_public_access_block.this["tfstate"].block_public_policy
      && aws_s3_bucket_public_access_block.this["tfstate"].ignore_public_acls && aws_s3_bucket_public_access_block.this["tfstate"].restrict_public_buckets
    )
    error_message = "Public access to the state bucket is blocked."
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_s3_bucket_policy.this["tfstate"].policy).Statement :
      s.Effect == "Deny" && s.Principal == "*" && s.Action == "s3:*" && s.Condition == { Bool = { "aws:SecureTransport" = "false" } }
      && toset(s.Resource) == toset(["arn:aws:s3:::sereno-tfstate-111111111111", "arn:aws:s3:::sereno-tfstate-111111111111/*"])
    ])
    error_message = "The state bucket refuses every request that is not over TLS."
  }
}

run "state_readable_only_by_terraform_roles" {
  command = plan

  variables {
    env = "prod"
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_s3_bucket_policy.this["tfstate"].policy).Statement :
      s.Effect == "Deny" && s.Principal == "*" && s.Action == "s3:*"
      && toset(s.Resource) == toset(["arn:aws:s3:::sereno-tfstate-111111111111", "arn:aws:s3:::sereno-tfstate-111111111111/*"])
      && toset(try(s.Condition.ArnNotEquals["aws:PrincipalArn"], [])) == toset([
        "arn:aws:iam::111111111111:role/OrganizationAccountAccessRole",
        "arn:aws:iam::111111111111:role/github-terraform-plan",
        "arn:aws:iam::111111111111:role/github-terraform-apply",
      ])
    ])
    error_message = "In a member account only the founder's access role and the two Terraform roles may touch the state."
  }
}

run "prod_apply_only_from_main" {
  command = plan

  variables {
    env = "prod"
  }

  assert {
    condition     = module.github_oidc[0].role_subjects["github-terraform-apply"] == ["repo:DavidZapataOh@37819456/sereno-web@1460251128:ref:refs/heads/main"]
    error_message = "The prod apply role trusts only workflows on main."
  }

  # backup-checks.yml proves, as the account's administrator, that the locked vaults refuse a deletion.
  assert {
    condition = toset(module.github_oidc[0].role_workflows["github-terraform-apply"]) == toset([
      "DavidZapataOh/sereno-web/.github/workflows/infra.yml@refs/heads/main",
      "DavidZapataOh/sereno-web/.github/workflows/backup-checks.yml@refs/heads/main",
    ])
    error_message = "The prod apply role trusts only the infra and backup-checks workflows on main, not any workflow that runs on main."
  }

  assert {
    condition     = module.github_oidc[0].role_workflows["github-terraform-plan"] == null
    error_message = "The plan role is not pinned to a workflow."
  }

  assert {
    condition = toset(module.github_oidc[0].role_subjects["github-terraform-plan"]) == toset([
      "repo:DavidZapataOh@37819456/sereno-web@1460251128:pull_request",
      "repo:DavidZapataOh@37819456/sereno-web@1460251128:ref:refs/heads/main",
    ])
    error_message = "The plan role trusts pull requests and main."
  }

  assert {
    condition     = toset(keys(module.github_oidc[0].role_arns)) == toset(["github-terraform-plan", "github-terraform-apply", "github-deploy"])
    error_message = "Each member account has exactly the plan, apply and deploy roles."
  }
}

# Staging sessions run in .github/workflows/staging.yml, which applies and destroys only staging.
run "staging_apply_role_also_trusts_the_staging_workflow" {
  command = plan

  variables {
    env = "staging"
  }

  assert {
    condition     = module.github_oidc[0].role_subjects["github-terraform-apply"] == ["repo:DavidZapataOh@37819456/sereno-web@1460251128:ref:refs/heads/main"]
    error_message = "The staging apply role trusts only workflows on main."
  }

  assert {
    condition = toset(module.github_oidc[0].role_workflows["github-terraform-apply"]) == toset([
      "DavidZapataOh/sereno-web/.github/workflows/infra.yml@refs/heads/main",
      "DavidZapataOh/sereno-web/.github/workflows/staging.yml@refs/heads/main",
      "DavidZapataOh/sereno-web/.github/workflows/region-drill.yml@refs/heads/main",
    ])
    error_message = "The staging apply role trusts the infra, staging and region drill workflows on main, and no other."
  }

  # The region drill applies the recovery stack for up to its 4-hour budget plus the backups before it.
  assert {
    condition     = module.github_oidc[0].role_max_session_hours["github-terraform-apply"] == 6 && module.github_oidc[0].role_max_session_hours["github-terraform-plan"] == 1
    error_message = "The staging apply role's sessions last 6 hours; every other role keeps one hour."
  }
}

run "prod_deploy_role_only_from_release_and_deploy_workflows" {
  command = plan

  variables {
    env = "prod"
  }

  assert {
    condition     = module.github_oidc[0].role_subjects["github-deploy"] == ["repo:DavidZapataOh@37819456/sereno-web@1460251128:ref:refs/heads/main"]
    error_message = "The deploy role trusts only workflows on main."
  }

  assert {
    condition = toset(module.github_oidc[0].role_workflows["github-deploy"]) == toset([
      "DavidZapataOh/sereno-web/.github/workflows/release.yml@refs/heads/main",
      "DavidZapataOh/sereno-web/.github/workflows/deploy-prod.yml@refs/heads/main",
    ])
    error_message = "In prod the deploy role trusts the release and deploy workflows on main, and no drill."
  }

  assert {
    condition     = !contains(keys(module.github_oidc[0].role_state_access), "github-deploy")
    error_message = "The deploy role has no access to the Terraform state."
  }
}

run "deploy_role_publishes_releases_and_runs_commands_on_the_host" {
  command = plan

  variables {
    env = "prod"
  }

  assert {
    condition = toset(flatten([
      for s in jsondecode(module.github_oidc[0].role_policies["github-deploy"]).Statement : s.Action
      ])) == toset([
      "s3:PutObject", "ssm:SendCommand", "ssm:GetParameter", "ssm:PutParameter",
      "ssm:GetCommandInvocation", "ssm:DescribeInstanceInformation", "ec2:DescribeInstances",
    ]) && alltrue([for s in jsondecode(module.github_oidc[0].role_policies["github-deploy"]).Statement : s.Effect == "Allow"])
    error_message = "The deploy role may publish releases, run commands and follow them, record deployed commits, and nothing else."
  }

  assert {
    condition = [
      for s in jsondecode(module.github_oidc[0].role_policies["github-deploy"]).Statement :
      jsonencode([s.Action, s.Resource]) if contains(flatten([s.Action]), "ssm:PutParameter")
      ] == [
      jsonencode([["ssm:GetParameter", "ssm:PutParameter"], [
        "arn:aws:ssm:us-east-1:111111111111:parameter/sereno/prod/deployed/api",
        "arn:aws:ssm:us-east-1:111111111111:parameter/sereno/prod/deployed/worker",
      ]]),
    ]
    error_message = "The deploy role reads and writes only prod's deployed-commit parameters."
  }

  assert {
    condition = keys(aws_ssm_parameter.deployed) == ["api", "worker"] && alltrue([
      for service, parameter in aws_ssm_parameter.deployed :
      parameter.name == "/sereno/prod/deployed/${service}" && parameter.value == "none" && parameter.type == "String"
    ])
    error_message = "Prod has a deployed-commit parameter per service, none until the first promoted release."
  }

  assert {
    condition = alltrue([
      for s in jsondecode(module.github_oidc[0].role_policies["github-deploy"]).Statement :
      s.Resource == "arn:aws:s3:::sereno-artifacts-111111111111/releases/*" if s.Action == "s3:PutObject"
    ])
    error_message = "The deploy role writes only under releases/ in the artifacts bucket."
  }

  assert {
    condition = [
      for s in jsondecode(module.github_oidc[0].role_policies["github-deploy"]).Statement :
      jsonencode([s.Resource, try(s.Condition, null)]) if s.Action == "ssm:SendCommand"
      ] == [
      jsonencode(["arn:aws:ec2:us-east-1:111111111111:instance/*", { StringEquals = { "ssm:resourceTag/component" = "host" } }]),
      jsonencode(["arn:aws:ssm:us-east-1::document/AWS-RunShellScript", null]),
    ]
    error_message = "The deploy role runs only AWS-RunShellScript, and only on instances tagged component=host."
  }

  assert {
    condition = toset(flatten([
      for s in jsondecode(module.github_oidc[0].role_policies["github-deploy"]).Statement : s.Resource if s.Action == "ssm:GetParameter"
      ])) == toset([
      "arn:aws:ssm:us-east-1:111111111111:parameter/sereno/prod/host/instance_id",
      "arn:aws:ssm:us-east-1:111111111111:parameter/sereno/prod/release-signing/public-key",
    ])
    error_message = "The deploy role reads only its environment's host id and release public key parameters."
  }
}

run "releases_are_signed_with_a_kms_key_whose_public_key_is_published" {
  command = plan

  variables {
    env = "prod"
  }

  assert {
    condition = (
      aws_kms_key.release_signing[0].key_usage == "SIGN_VERIFY" && aws_kms_key.release_signing[0].customer_master_key_spec == "ECC_NIST_P256"
      && aws_kms_key.release_signing[0].deletion_window_in_days == 30
    )
    error_message = "The release key is an ECC P-256 signing key with the longest deletion window."
  }

  assert {
    condition     = aws_kms_alias.release_signing[0].name == "alias/sereno-release-signing" && aws_kms_alias.release_signing[0].target_key_id == aws_kms_key.release_signing[0].key_id
    error_message = "release.yml and full-cycle.sh sign with awskms:///alias/sereno-release-signing."
  }

  assert {
    condition = (
      aws_ssm_parameter.release_signing_public_key[0].name == "/sereno/prod/release-signing/public-key"
      && aws_ssm_parameter.release_signing_public_key[0].type == "String"
    )
    error_message = "The release key's public key is published in SSM, where the hosts read it (release_signing.tftest.hcl checks its value)."
  }
}

run "only_the_deploy_role_and_the_founder_sign_and_no_ci_role_deletes_the_key" {
  command = plan

  variables {
    env = "staging"
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_kms_key.release_signing[0].policy).Statement :
      s.Effect == "Allow" && s.Principal == { AWS = "arn:aws:iam::111111111111:role/github-deploy" }
      && toset(flatten([s.Action])) == toset(["kms:Sign", "kms:GetPublicKey", "kms:DescribeKey"])
    ])
    error_message = "The deploy role may sign and read the public key, and nothing else."
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_kms_key.release_signing[0].policy).Statement :
      s.Effect == "Deny" && s.Principal == { AWS = "*" } && toset(flatten([s.Action])) == toset(["kms:Sign"])
      && toset(try(s.Condition.ArnNotEquals["aws:PrincipalArn"], [])) == toset([
        "arn:aws:iam::111111111111:role/github-deploy",
        "arn:aws:iam::111111111111:role/OrganizationAccountAccessRole",
      ])
    ])
    error_message = "No one but the deploy role and the founder signs with the release key: the key policy's deny overrides any IAM allow, AdministratorAccess included."
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_kms_key.release_signing[0].policy).Statement :
      s.Effect == "Deny" && s.Principal == { AWS = "*" }
      && length(setsubtract(toset(["kms:ScheduleKeyDeletion", "kms:DisableKey", "kms:PutKeyPolicy", "kms:UpdateAlias", "kms:DeleteAlias"]), toset(flatten([s.Action])))) == 0
      && try(s.Condition.ArnNotEquals["aws:PrincipalArn"], null) == "arn:aws:iam::111111111111:role/OrganizationAccountAccessRole"
    ])
    error_message = "Only the founder may delete or disable the release key, change its policy or move its alias; the key policy's deny binds every other principal, AdministratorAccess roles included."
  }
}

run "staging_deploy_role_also_trusts_the_drills" {
  command = plan

  variables {
    env = "staging"
  }

  assert {
    condition = toset(module.github_oidc[0].role_workflows["github-deploy"]) == toset([
      "DavidZapataOh/sereno-web/.github/workflows/release.yml@refs/heads/main",
      "DavidZapataOh/sereno-web/.github/workflows/deploy-prod.yml@refs/heads/main",
      "DavidZapataOh/sereno-web/.github/workflows/canary-drill.yml@refs/heads/main",
      "DavidZapataOh/sereno-web/.github/workflows/migration-drill.yml@refs/heads/main",
    ])
    error_message = "In staging the deploy role also trusts the drill workflows on main."
  }

  assert {
    condition = anytrue([
      for s in jsondecode(module.github_oidc[0].role_policies["github-deploy"]).Statement :
      contains(flatten([s.Resource]), "arn:aws:ssm:us-east-1:111111111111:parameter/sereno/staging/host/instance_id")
    ])
    error_message = "In staging the deploy role reads staging's host id parameter."
  }

  assert {
    condition = length(aws_ssm_parameter.deployed) == 0 && !anytrue([
      for s in jsondecode(module.github_oidc[0].role_policies["github-deploy"]).Statement : contains(flatten([s.Action]), "ssm:PutParameter")
    ])
    error_message = "Staging deploys nothing it records: no deployed-commit parameter and no ssm:PutParameter."
  }
}

run "only_the_deploy_role_and_the_founder_write_releases" {
  command = plan

  variables {
    env = "staging"
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_s3_bucket_policy.this["artifacts"].policy).Statement :
      s.Effect == "Deny" && s.Principal == "*"
      && toset(s.Action) == toset(["s3:PutObject*", "s3:DeleteObject*"])
      && s.Resource == "arn:aws:s3:::sereno-artifacts-111111111111/releases/*"
      && toset(try(s.Condition.ArnNotEquals["aws:PrincipalArn"], [])) == toset([
        "arn:aws:iam::111111111111:role/OrganizationAccountAccessRole",
        "arn:aws:iam::111111111111:role/github-deploy",
      ])
    ])
    error_message = "Only the deploy role and the founder's access role may write or delete releases; the host only reads them."
  }

  assert {
    condition = alltrue([
      for s in jsondecode(aws_s3_bucket_policy.this["artifacts"].policy).Statement :
      !can(regex("/caddy/", jsonencode(s.Resource)))
    ])
    error_message = "The bucket policy leaves caddy/ to the host's own permissions (certificate backups)."
  }
}

run "plan_role_cannot_read_data" {
  command = plan

  variables {
    env = "staging"
  }

  assert {
    condition     = aws_iam_role_policy.plan_denies[0].role == "github-terraform-plan"
    error_message = "The denies apply to the plan role."
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_iam_role_policy.plan_denies[0].policy).Statement :
      s.Effect == "Deny" && toset(s.Action) == toset(["s3:GetObject", "s3:GetObjectVersion"])
      && contains(flatten([s.Resource]), "arn:aws:s3:::sereno-artifacts-111111111111/caddy/*")
    ])
    error_message = "The plan role may not read Caddy's certificates and private keys, current or past versions."
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_iam_role_policy.plan_denies[0].policy).Statement :
      s.Effect == "Deny" && s.Resource == "*"
      && length(setsubtract(toset(["dynamodb:GetItem", "dynamodb:BatchGetItem", "dynamodb:Query", "dynamodb:Scan"]), toset(s.Action))) == 0
    ])
    error_message = "The plan role may not read DynamoDB items."
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_iam_role_policy.plan_denies[0].policy).Statement :
      s.Effect == "Deny" && s.Resource == "*"
      && length(setsubtract(toset([
        "logs:GetLogEvents", "logs:FilterLogEvents", "logs:StartQuery", "logs:GetQueryResults",
        "rds:DownloadDBLogFilePortion", "rds:DownloadCompleteDBLogFile",
        "logs:StartLiveTail", "logs:GetLogObject", "logs:GetLogRecord",
        "ssm:GetCommandInvocation", "ssm:ListCommandInvocations",
        "ec2:GetConsoleOutput", "ec2:GetConsoleScreenshot",
      ]), toset(s.Action))) == 0
    ])
    error_message = "The plan role may not read log events, database logs, Run Command output or instance consoles."
  }
}

run "management_has_no_ci_roles" {
  command = plan

  variables {
    env = "management"
  }

  assert {
    condition     = length(module.github_oidc) == 0 && length(aws_iam_role_policy.plan_denies) == 0
    error_message = "The management account has no CI roles; organization is applied by hand."
  }

  assert {
    condition     = keys(aws_s3_bucket.this) == ["tfstate"] && length(aws_s3_bucket_replication_configuration.artifacts) == 0 && length(aws_secretsmanager_secret.temporal_rotator) == 0 && length(aws_kms_key.release_signing) == 0
    error_message = "The management account runs no stack: no artifacts bucket, no rotator key and no release key."
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_s3_bucket_policy.this["tfstate"].policy).Statement :
      s.Effect == "Deny" && try(s.Condition.ArnNotEquals["aws:PrincipalArn"], null) == ["arn:aws:iam::111111111111:user/founder"]
    ])
    error_message = "In the management account only the founder may touch the state."
  }
}

run "artifacts_bucket_hardened" {
  command = plan

  variables {
    env = "staging"
  }

  assert {
    condition     = aws_s3_bucket.this["artifacts"].bucket == "sereno-artifacts-111111111111" && !aws_s3_bucket.this["artifacts"].force_destroy
    error_message = "The artifacts bucket is sereno-artifacts-<account_id> and outlives staging sessions."
  }

  assert {
    condition = (
      aws_s3_bucket_versioning.this["artifacts"].versioning_configuration[0].status == "Enabled"
      && alltrue(flatten([for r in aws_s3_bucket_server_side_encryption_configuration.this["artifacts"].rule : [for d in r.apply_server_side_encryption_by_default : d.sse_algorithm == "AES256"]]))
      && aws_s3_bucket_public_access_block.this["artifacts"].block_public_acls && aws_s3_bucket_public_access_block.this["artifacts"].block_public_policy
      && aws_s3_bucket_public_access_block.this["artifacts"].ignore_public_acls && aws_s3_bucket_public_access_block.this["artifacts"].restrict_public_buckets
    )
    error_message = "The artifacts bucket is versioned, encrypted with SSE-S3 and closed to the public."
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_s3_bucket_policy.this["artifacts"].policy).Statement :
      s.Effect == "Deny" && s.Principal == "*" && s.Action == "s3:*" && s.Condition == { Bool = { "aws:SecureTransport" = "false" } }
      && toset(s.Resource) == toset(["arn:aws:s3:::sereno-artifacts-111111111111", "arn:aws:s3:::sereno-artifacts-111111111111/*"])
    ])
    error_message = "The artifacts bucket refuses every request that is not over TLS."
  }

  assert {
    condition     = output.artifacts_bucket_name == "sereno-artifacts-111111111111" && output.artifacts_bucket_arn == "arn:aws:s3:::sereno-artifacts-111111111111"
    error_message = "Consumers read the artifacts bucket from the bootstrap outputs."
  }
}

# A recovery host in us-east-2 installs releases and reads its files from there while us-east-1 is lost.
run "artifacts_replicated_to_the_recovery_region" {
  command = plan

  variables {
    env = "staging"
  }

  assert {
    condition = (
      aws_s3_bucket.this["artifacts-recovery"].bucket == "sereno-artifacts-recovery-111111111111"
      && aws_s3_bucket.this["artifacts-recovery"].region == "us-east-2"
      && !aws_s3_bucket.this["artifacts-recovery"].force_destroy && !aws_s3_bucket.this["artifacts-recovery"].object_lock_enabled
    )
    error_message = "The artifacts replica is sereno-artifacts-recovery-<account_id> in us-east-2, kept like the primary, without object lock."
  }

  assert {
    condition = (
      aws_s3_bucket_versioning.this["artifacts-recovery"].versioning_configuration[0].status == "Enabled"
      && aws_s3_bucket_versioning.this["artifacts-recovery"].region == "us-east-2"
      && alltrue(flatten([for r in aws_s3_bucket_server_side_encryption_configuration.this["artifacts-recovery"].rule : [for d in r.apply_server_side_encryption_by_default : d.sse_algorithm == "AES256"]]))
      && aws_s3_bucket_public_access_block.this["artifacts-recovery"].restrict_public_buckets && aws_s3_bucket_public_access_block.this["artifacts-recovery"].block_public_policy
      && aws_s3_bucket_policy.this["artifacts-recovery"].region == "us-east-2"
    )
    error_message = "The replica is versioned (replication requires it), encrypted with SSE-S3 like its source and closed to the public."
  }

  assert {
    condition = (
      aws_s3_bucket_replication_configuration.artifacts[0].bucket == "sereno-artifacts-111111111111"
      && aws_s3_bucket_replication_configuration.artifacts[0].role == "arn:aws:iam::111111111111:role/sereno-artifacts-replication"
      && aws_iam_role.artifacts_replication[0].name == "sereno-artifacts-replication"
      && toset([for r in aws_s3_bucket_replication_configuration.artifacts[0].rule : r.filter[0].prefix]) == toset(["releases/", "config/", "caddy/"])
      && alltrue([
        for r in aws_s3_bucket_replication_configuration.artifacts[0].rule :
        r.status == "Enabled" && r.destination[0].bucket == "arn:aws:s3:::sereno-artifacts-recovery-111111111111"
        && r.delete_marker_replication[0].status == "Enabled"
      ])
    )
    error_message = "Staging replicates releases/, config/ and caddy/ (the host restores its certificates) to the replica, deletions included."
  }

  assert {
    condition     = output.artifacts_replica_bucket_name == "sereno-artifacts-recovery-111111111111"
    error_message = "The recovery root reads the replica's name from the bootstrap outputs."
  }
}

run "prod_replicates_releases_and_host_files_only" {
  command = plan

  variables {
    env = "prod"
  }

  assert {
    condition     = toset([for r in aws_s3_bucket_replication_configuration.artifacts[0].rule : r.filter[0].prefix]) == toset(["releases/", "config/"])
    error_message = "Prod keeps no certificates in the artifacts bucket: it replicates releases/ and config/."
  }

  assert {
    condition     = length(distinct([for r in aws_s3_bucket_replication_configuration.artifacts[0].rule : r.priority])) == 2
    error_message = "Each replication rule has its own priority, as S3 requires of rules with filters."
  }
}

# S3 assumes the role for this bucket only; it reads only the replicated prefixes and writes them only to the replica.
run "replication_role_is_least_privilege" {
  command = plan

  variables {
    env = "prod"
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_iam_role.artifacts_replication[0].assume_role_policy).Statement :
      s.Principal == { Service = "s3.amazonaws.com" } && s.Action == "sts:AssumeRole"
      && s.Condition == {
        StringEquals = { "aws:SourceAccount" = "111111111111" }
        ArnLike      = { "aws:SourceArn" = "arn:aws:s3:::sereno-artifacts-111111111111" }
      }
    ])
    error_message = "Only S3, on behalf of the account's artifacts bucket, assumes the replication role."
  }

  assert {
    condition = toset([
      for s in jsondecode(aws_iam_role_policy.artifacts_replication[0].policy).Statement : jsonencode([s.Effect, toset(s.Action), toset(flatten([s.Resource]))])
      ]) == toset([
      jsonencode(["Allow", toset(["s3:GetReplicationConfiguration", "s3:ListBucket"]), toset(["arn:aws:s3:::sereno-artifacts-111111111111"])]),
      jsonencode(["Allow", toset(["s3:GetObjectVersionForReplication", "s3:GetObjectVersionAcl", "s3:GetObjectVersionTagging"]), toset([
        "arn:aws:s3:::sereno-artifacts-111111111111/releases/*", "arn:aws:s3:::sereno-artifacts-111111111111/config/*",
      ])]),
      jsonencode(["Allow", toset(["s3:ReplicateObject", "s3:ReplicateDelete", "s3:ReplicateTags"]), toset([
        "arn:aws:s3:::sereno-artifacts-recovery-111111111111/releases/*", "arn:aws:s3:::sereno-artifacts-recovery-111111111111/config/*",
      ])]),
    ])
    error_message = "The replication role reads the replicated prefixes' versions and writes them to the replica, and nothing else."
  }
}

run "only_replication_fills_the_replica" {
  command = plan

  variables {
    env = "staging"
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_s3_bucket_policy.this["artifacts-recovery"].policy).Statement :
      s.Effect == "Deny" && s.Principal == "*" && s.Action == "s3:*" && s.Condition == { Bool = { "aws:SecureTransport" = "false" } }
      && toset(s.Resource) == toset(["arn:aws:s3:::sereno-artifacts-recovery-111111111111", "arn:aws:s3:::sereno-artifacts-recovery-111111111111/*"])
    ])
    error_message = "The replica refuses every request that is not over TLS."
  }

  # The deploy role publishes to the primary only; a release reaches the replica by replication.
  assert {
    condition = anytrue([
      for s in jsondecode(aws_s3_bucket_policy.this["artifacts-recovery"].policy).Statement :
      s.Effect == "Deny" && s.Principal == "*" && toset(s.Action) == toset(["s3:PutObject*", "s3:DeleteObject*"])
      && s.Resource == "arn:aws:s3:::sereno-artifacts-recovery-111111111111/releases/*"
      && try(s.Condition.ArnNotEquals["aws:PrincipalArn"], null) == ["arn:aws:iam::111111111111:role/OrganizationAccountAccessRole"]
    ])
    error_message = "No one but the founder writes or deletes releases in the replica; the deploy role writes only to the primary."
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_s3_bucket_policy.this["artifacts-recovery"].policy).Statement :
      s.Effect == "Deny" && s.Principal == "*" && toset(s.Action) == toset(["s3:ReplicateObject", "s3:ReplicateDelete", "s3:ReplicateTags"])
      && s.Resource == "arn:aws:s3:::sereno-artifacts-recovery-111111111111/*"
      && try(s.Condition.ArnNotEquals["aws:PrincipalArn"], null) == ["arn:aws:iam::111111111111:role/sereno-artifacts-replication"]
    ])
    error_message = "Only the replication role replicates into the replica."
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_iam_role_policy.plan_denies[0].policy).Statement :
      s.Effect == "Deny" && toset(s.Action) == toset(["s3:GetObject", "s3:GetObjectVersion"])
      && contains(flatten([s.Resource]), "arn:aws:s3:::sereno-artifacts-recovery-111111111111/caddy/*")
    ])
    error_message = "The plan role may not read the replicated certificates either."
  }
}

# The recovery root keeps its state in the recovery region, so a recovery needs nothing from us-east-1.
run "recovery_state_bucket_in_the_recovery_region" {
  command = plan

  variables {
    env = "staging"
  }

  assert {
    condition = (
      aws_s3_bucket.this["tfstate-recovery"].bucket == "sereno-tfstate-recovery-111111111111"
      && aws_s3_bucket.this["tfstate-recovery"].region == "us-east-2"
      && !aws_s3_bucket.this["tfstate-recovery"].force_destroy && !aws_s3_bucket.this["tfstate-recovery"].object_lock_enabled
    )
    error_message = "The recovery state bucket is sereno-tfstate-recovery-<account_id> in us-east-2, kept like the state bucket, without object lock."
  }

  assert {
    condition = (
      aws_s3_bucket_versioning.this["tfstate-recovery"].versioning_configuration[0].status == "Enabled"
      && alltrue(flatten([for r in aws_s3_bucket_server_side_encryption_configuration.this["tfstate-recovery"].rule : [for d in r.apply_server_side_encryption_by_default : d.sse_algorithm == "AES256"]]))
      && aws_s3_bucket_public_access_block.this["tfstate-recovery"].restrict_public_buckets && aws_s3_bucket_public_access_block.this["tfstate-recovery"].block_public_policy
      && aws_s3_bucket_lifecycle_configuration.this["tfstate-recovery"].rule[0].noncurrent_version_expiration[0].noncurrent_days == 90
    )
    error_message = "The recovery state bucket keeps every version of the state for 90 days, encrypted and closed to the public."
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_s3_bucket_policy.this["tfstate-recovery"].policy).Statement :
      s.Effect == "Deny" && s.Principal == "*" && s.Action == "s3:*" && s.Condition == { Bool = { "aws:SecureTransport" = "false" } }
      && toset(s.Resource) == toset(["arn:aws:s3:::sereno-tfstate-recovery-111111111111", "arn:aws:s3:::sereno-tfstate-recovery-111111111111/*"])
    ])
    error_message = "The recovery state bucket refuses every request that is not over TLS."
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_s3_bucket_policy.this["tfstate-recovery"].policy).Statement :
      s.Effect == "Deny" && s.Principal == "*" && s.Action == "s3:*"
      && toset(s.Resource) == toset(["arn:aws:s3:::sereno-tfstate-recovery-111111111111", "arn:aws:s3:::sereno-tfstate-recovery-111111111111/*"])
      && toset(try(s.Condition.ArnNotEquals["aws:PrincipalArn"], [])) == toset([
        "arn:aws:iam::111111111111:role/OrganizationAccountAccessRole",
        "arn:aws:iam::111111111111:role/github-terraform-plan",
        "arn:aws:iam::111111111111:role/github-terraform-apply",
      ])
    ])
    error_message = "Only the founder's access role and the two Terraform roles may touch the recovery state."
  }

  assert {
    condition     = output.recovery_state_bucket_name == "sereno-tfstate-recovery-111111111111"
    error_message = "The recovery root's backend reads the bucket's name from the bootstrap outputs."
  }
}

run "rotator_secret_is_empty_on_managed_key" {
  command = plan

  variables {
    env = "staging"
  }

  assert {
    condition     = aws_secretsmanager_secret.temporal_rotator[0].name == "sereno/staging/temporal/rotator-api-key" && aws_secretsmanager_secret.temporal_rotator[0].kms_key_id == null
    error_message = "The rotator key is sereno/<stack>/temporal/rotator-api-key on the AWS managed key aws/secretsmanager."
  }

  assert {
    condition     = output.temporal_rotator_secret_arn == aws_secretsmanager_secret.temporal_rotator[0].arn
    error_message = "The secrets module reads the rotator key ARN from bootstrap."
  }
}

run "rejects_unknown_env" {
  command = plan

  variables {
    env = "dev"
  }

  expect_failures = [var.env]
}
