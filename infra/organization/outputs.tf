output "account_ids" {
  description = "Member account IDs by environment."
  value       = { for env, account in aws_organizations_account.this : env => account.id }
}
