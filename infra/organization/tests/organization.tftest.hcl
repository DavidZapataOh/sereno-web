mock_provider "aws" {
  mock_data "aws_organizations_organization" {
    defaults = {
      roots = [{ id = "r-mock", arn = "arn:aws:organizations::111111111111:root/o-mock/r-mock", name = "Root", policy_types = [] }]
    }
  }
}

run "two_member_accounts_with_admin_role" {
  command = plan

  assert {
    condition     = sort(keys(aws_organizations_account.this)) == tolist(["prod", "staging"]) && alltrue([for a in aws_organizations_account.this : a.role_name == "OrganizationAccountAccessRole" && !a.close_on_deletion])
    error_message = "Expected exactly prod and staging, each with OrganizationAccountAccessRole and close_on_deletion = false."
  }
}

run "emails_are_company_aliases" {
  command = plan

  assert {
    condition     = aws_organizations_account.this["prod"].email == "accounts+prod@sereno.finance" && aws_organizations_account.this["staging"].email == "accounts+staging@sereno.finance"
    error_message = "Member account root emails must be plus-aliases of accounts@sereno.finance."
  }
}

run "budgets_per_account" {
  command = plan

  assert {
    condition     = aws_budgets_budget.this["staging"].limit_amount == "15" && aws_budgets_budget.this["prod"].limit_amount == "130"
    error_message = "Monthly budgets must be USD 15 for staging and USD 130 for prod."
  }
}

run "budget_alerts_at_80_actual_and_100_forecasted" {
  command = plan

  assert {
    condition = alltrue([
      for b in aws_budgets_budget.this :
      b.time_unit == "MONTHLY" && b.budget_type == "COST" &&
      toset([for n in b.notification : "${n.notification_type}:${n.threshold}:${join(",", n.subscriber_email_addresses)}"]) ==
      toset(["ACTUAL:80:accounts@sereno.finance", "FORECASTED:100:accounts@sereno.finance"])
    ])
    error_message = "Each budget must alert accounts@sereno.finance at 80 % actual and 100 % forecasted monthly cost."
  }
}
