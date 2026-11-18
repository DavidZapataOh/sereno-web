output "role_arns" {
  description = "ARN of each CI role, by name."
  value       = { for name, role in aws_iam_role.this : name => role.arn }
}

output "role_subjects" {
  description = "OIDC subjects each role trusts, read back from its trust policy."
  value       = { for name, role in aws_iam_role.this : name => jsondecode(role.assume_role_policy).Statement[0].Condition.StringEquals["${local.issuer}:sub"] }
}
