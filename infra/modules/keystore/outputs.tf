output "table_name" {
  description = "Key store table name, sereno-keystore."
  value       = aws_dynamodb_table.keystore.name
}

output "table_arn" {
  description = "Key store table ARN."
  value       = aws_dynamodb_table.keystore.arn
}
