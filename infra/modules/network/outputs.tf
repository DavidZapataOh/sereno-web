output "vpc_id" {
  description = "VPC ID."
  value       = aws_vpc.this.id
}

output "az" {
  description = "Zone of the host subnet."
  value       = var.az
}

output "public_subnet_id" {
  description = "Subnet of the host."
  value       = aws_subnet.public.id
}

output "db_subnet_ids" {
  description = "Database subnet IDs, one per zone in db_azs order."
  value       = [for az in var.db_azs : aws_subnet.db[az].id]
}

output "host_security_group_id" {
  description = "Security group of the host."
  value       = aws_security_group.host.id
}

output "db_security_group_id" {
  description = "Security group of the database."
  value       = aws_security_group.db.id
}
