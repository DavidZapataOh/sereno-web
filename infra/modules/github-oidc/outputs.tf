output "role_arns" {
  description = "ARN of each CI role, by name."
  value       = { for name, role in aws_iam_role.this : name => role.arn }
}

output "role_subjects" {
  description = "OIDC subjects each role trusts, read back from its trust policy."
  value       = { for name, role in aws_iam_role.this : name => jsondecode(role.assume_role_policy).Statement[0].Condition.StringEquals["${local.issuer}:sub"] }
}

output "role_workflows" {
  description = "Workflows (job_workflow_ref) each role is pinned to, read back from its trust policy; null when not pinned."
  value       = { for name, role in aws_iam_role.this : name => try(jsondecode(role.assume_role_policy).Statement[0].Condition.StringEquals["${local.issuer}:job_workflow_ref"], null) }
}

output "role_policies" {
  description = "Inline policy of each CI role that has one, by name."
  value       = { for name, policy in aws_iam_role_policy.inline : name => policy.policy }
}

output "role_state_access" {
  description = "State access policy attached to each CI role that touches the state, by name."
  value       = { for name, policy in aws_iam_role_policy.state : name => policy.name }
}

output "role_max_session_hours" {
  description = "Hours one session of each role lasts, by role name."
  value       = { for name, role in var.roles : name => role.max_session_hours }
}
