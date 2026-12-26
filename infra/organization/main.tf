# The organization already exists and is managed outside Terraform.
data "aws_organizations_organization" "this" {}

resource "aws_organizations_account" "this" {
  for_each = var.member_accounts

  name                       = "sereno-${each.key}"
  email                      = each.value.email
  parent_id                  = data.aws_organizations_organization.this.roots[0].id
  role_name                  = "OrganizationAccountAccessRole"
  iam_user_access_to_billing = "DENY"
  close_on_deletion          = false

  lifecycle {
    # Closing a member account is irreversible for 90 days.
    prevent_destroy = true
    # AWS does not return these after creation; required for `terraform import`.
    # https://registry.terraform.io/providers/hashicorp/aws/6.71.0/docs/resources/organizations_account#import
    ignore_changes = [role_name, iam_user_access_to_billing]
  }
}

resource "aws_budgets_budget" "this" {
  for_each = var.member_accounts

  name         = "sereno-${each.key}-monthly"
  budget_type  = "COST"
  limit_amount = tostring(each.value.monthly_budget_usd)
  limit_unit   = "USD"
  time_unit    = "MONTHLY"

  cost_filter {
    name   = "LinkedAccount"
    values = [aws_organizations_account.this[each.key].id]
  }

  notification {
    comparison_operator        = "GREATER_THAN"
    threshold                  = 80
    threshold_type             = "PERCENTAGE"
    notification_type          = "ACTUAL"
    subscriber_email_addresses = [var.budget_alert_email]
  }

  notification {
    comparison_operator        = "GREATER_THAN"
    threshold                  = 100
    threshold_type             = "PERCENTAGE"
    notification_type          = "FORECASTED"
    subscriber_email_addresses = [var.budget_alert_email]
  }
}
