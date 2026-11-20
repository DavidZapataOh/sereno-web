mock_provider "aws" {
  mock_resource "aws_iam_openid_connect_provider" {
    defaults = {
      arn = "arn:aws:iam::111111111111:oidc-provider/token.actions.githubusercontent.com"
    }
  }
}

variables {
  repository       = "DavidZapataOh@37819456/sereno-web@1460251128"
  state_bucket_arn = "arn:aws:s3:::sereno-tfstate-111111111111"
  roles = {
    github-terraform-plan = {
      subjects     = ["pull_request", "ref:refs/heads/main"]
      policy_arns  = ["arn:aws:iam::aws:policy/ReadOnlyAccess"]
      state_access = "read"
    }
    github-terraform-apply = {
      subjects     = ["ref:refs/heads/main"]
      workflows    = [".github/workflows/infra.yml@refs/heads/main"]
      policy_arns  = ["arn:aws:iam::aws:policy/AdministratorAccess"]
      state_access = "write"
    }
  }
}

run "github_provider" {
  command = plan

  assert {
    condition     = aws_iam_openid_connect_provider.github.url == "https://token.actions.githubusercontent.com" && toset(aws_iam_openid_connect_provider.github.client_id_list) == toset(["sts.amazonaws.com"])
    error_message = "The OIDC provider is GitHub Actions' issuer with the STS audience."
  }
}

run "trust_is_exact" {
  command = apply

  assert {
    condition = alltrue([
      for name, role in var.roles :
      length(jsondecode(aws_iam_role.this[name].assume_role_policy).Statement) == 1
      && jsondecode(aws_iam_role.this[name].assume_role_policy).Statement[0].Action == "sts:AssumeRoleWithWebIdentity"
      && jsondecode(aws_iam_role.this[name].assume_role_policy).Statement[0].Principal.Federated == aws_iam_openid_connect_provider.github.arn
      && jsondecode(aws_iam_role.this[name].assume_role_policy).Statement[0].Condition.StringEquals["token.actions.githubusercontent.com:sub"] == [for s in role.subjects : "repo:${var.repository}:${s}"]
      && jsondecode(aws_iam_role.this[name].assume_role_policy).Statement[0].Condition.StringEquals["token.actions.githubusercontent.com:aud"] == "sts.amazonaws.com"
      && keys(jsondecode(aws_iam_role.this[name].assume_role_policy).Statement[0].Condition) == ["StringEquals"]
    ])
    error_message = "Each role trusts only GitHub's OIDC provider, for exactly its subjects of this repository and the STS audience."
  }

  assert {
    condition = alltrue([
      for name, role in var.roles :
      try(jsondecode(aws_iam_role.this[name].assume_role_policy).Statement[0].Condition.StringEquals["token.actions.githubusercontent.com:job_workflow_ref"], []) == [for w in role.workflows : "DavidZapataOh/sereno-web/${w}"]
    ])
    error_message = "A role with workflows trusts exactly those workflows of this repository (job_workflow_ref, by name); a role without them has no such condition."
  }

  assert {
    condition = alltrue([
      for name, role in var.roles :
      toset([for a in aws_iam_role_policy_attachment.this : a.policy_arn if a.role == name]) == toset(role.policy_arns)
    ])
    error_message = "Each role gets exactly its managed policies."
  }

  assert {
    condition     = output.role_arns == { for name, role in aws_iam_role.this : name => role.arn }
    error_message = "role_arns maps each role name to its ARN."
  }

  assert {
    condition     = output.role_subjects["github-terraform-apply"] == ["repo:DavidZapataOh@37819456/sereno-web@1460251128:ref:refs/heads/main"]
    error_message = "role_subjects reads the full subjects back from the trust policy."
  }
}

run "plan_role_writes_only_lock_files" {
  command = plan

  assert {
    condition = (
      toset(flatten([
        for s in jsondecode(aws_iam_role_policy.state["github-terraform-plan"].policy).Statement :
        s.Resource if length(setintersection(toset(flatten([s.Action])), toset(["s3:PutObject", "s3:DeleteObject"]))) > 0
      ])) == toset(["arn:aws:s3:::sereno-tfstate-111111111111/*.tflock"])
    )
    error_message = "The plan role may write and delete only lock files in the state bucket."
  }

  assert {
    condition = (
      toset(flatten([
        for s in jsondecode(aws_iam_role_policy.state["github-terraform-apply"].policy).Statement :
        s.Resource if contains(flatten([s.Action]), "s3:PutObject")
      ])) == toset(["arn:aws:s3:::sereno-tfstate-111111111111/*"])
    )
    error_message = "The apply role writes any state object."
  }

  assert {
    condition = alltrue([
      for name, _ in var.roles :
      anytrue([
        for s in jsondecode(aws_iam_role_policy.state[name].policy).Statement :
        contains(flatten([s.Action]), "s3:GetObject") && s.Resource == "arn:aws:s3:::sereno-tfstate-111111111111/*"
      ])
    ])
    error_message = "Both roles read the state."
  }
}

run "rejects_wildcards" {
  command = plan

  variables {
    roles = {
      github-terraform-apply = {
        subjects     = ["*"]
        policy_arns  = ["arn:aws:iam::aws:policy/AdministratorAccess"]
        state_access = "write"
      }
    }
  }

  expect_failures = [var.roles]
}

run "rejects_unknown_state_access" {
  command = plan

  variables {
    roles = {
      github-terraform-plan = {
        subjects     = ["pull_request"]
        policy_arns  = ["arn:aws:iam::aws:policy/ReadOnlyAccess"]
        state_access = "admin"
      }
    }
  }

  expect_failures = [var.roles]
}

run "rejects_mutable_repository_name" {
  command = plan

  variables {
    repository = "DavidZapataOh/sereno-web"
  }

  expect_failures = [var.repository]
}

run "rejects_wildcard_workflows" {
  command = plan

  variables {
    roles = {
      github-terraform-apply = {
        subjects     = ["ref:refs/heads/main"]
        workflows    = [".github/workflows/*@refs/heads/main"]
        policy_arns  = ["arn:aws:iam::aws:policy/AdministratorAccess"]
        state_access = "write"
      }
    }
  }

  expect_failures = [var.roles]
}

run "sessions_last_an_hour_unless_a_role_says_otherwise" {
  command = plan

  variables {
    roles = {
      github-terraform-plan = {
        subjects     = ["pull_request"]
        policy_arns  = ["arn:aws:iam::aws:policy/ReadOnlyAccess"]
        state_access = "read"
      }
      github-terraform-apply = {
        subjects          = ["ref:refs/heads/main"]
        policy_arns       = ["arn:aws:iam::aws:policy/AdministratorAccess"]
        state_access      = "write"
        max_session_hours = 6
      }
    }
  }

  assert {
    condition     = aws_iam_role.this["github-terraform-plan"].max_session_duration == 3600 && aws_iam_role.this["github-terraform-apply"].max_session_duration == 21600
    error_message = "A role's sessions last one hour by default, or the hours it asks for."
  }
}

run "rejects_sessions_beyond_twelve_hours" {
  command = plan

  variables {
    roles = {
      github-terraform-apply = {
        subjects          = ["ref:refs/heads/main"]
        policy_arns       = ["arn:aws:iam::aws:policy/AdministratorAccess"]
        state_access      = "write"
        max_session_hours = 13
      }
    }
  }

  expect_failures = [var.roles]
}
