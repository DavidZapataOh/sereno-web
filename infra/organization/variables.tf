variable "member_accounts" {
  description = "Member accounts by environment: root email and monthly cost budget in USD."
  type = map(object({
    email              = string
    monthly_budget_usd = number
  }))
  default = {
    # USD 104 AWS floor of the lean cost profile plus 25 %.
    prod = {
      email              = "accounts+prod@sereno.finance"
      monthly_budget_usd = 130
    }
    staging = {
      email              = "accounts+staging@sereno.finance"
      monthly_budget_usd = 15
    }
  }
}

variable "budget_alert_email" {
  description = "Address that receives the budget alerts."
  type        = string
  default     = "accounts@sereno.finance"
}
