output "secret_arns" {
  description = "ARN of each secret the host reads, by key. The rotator key is not among them."
  value       = { for k, s in aws_secretsmanager_secret.this : k => s.arn }
}

output "secret_names" {
  description = "Name of each secret, by key. Services that write the id into data (the Temporal codec key) use the name, never the ARN."
  value       = { for k, s in aws_secretsmanager_secret.this : k => s.name }
}

output "rotation_function_arn" {
  description = "ARN of the function that rotates the Temporal API key."
  value       = aws_lambda_function.rotation.arn
}
