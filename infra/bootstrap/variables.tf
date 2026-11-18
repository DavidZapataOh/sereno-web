variable "env" {
  description = "Account being bootstrapped: management (state bucket only), staging or prod."
  type        = string

  validation {
    condition     = contains(["management", "staging", "prod"], var.env)
    error_message = "env must be management, staging or prod."
  }
}

variable "assume_role_arn" {
  description = "Role assumed from the management account to reach a member account (OrganizationAccountAccessRole). Null in the management account and in CI, where the OIDC role is already in the account."
  type        = string
  default     = null

  validation {
    condition     = var.assume_role_arn == null || can(regex("^arn:aws:iam::[0-9]{12}:role/OrganizationAccountAccessRole$", var.assume_role_arn))
    error_message = "assume_role_arn must be a member account's OrganizationAccountAccessRole."
  }
}
