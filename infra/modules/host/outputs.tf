output "instance_id" {
  description = "Host instance id, the target of Session Manager and SSM deploy commands."
  value       = aws_instance.host.id
}

output "public_ip" {
  description = "Elastic IP of the host, the address of the DNS records."
  value       = aws_eip.host.public_ip
}

output "role_arn" {
  description = "Instance role ARN, the principal key and bucket policies name for the host."
  value       = aws_iam_role.host.arn
}
