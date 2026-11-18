output "bucket_names" {
  description = "Bucket name by purpose: documents."
  value       = { documents = aws_s3_bucket.documents.bucket }
}

output "bucket_arns" {
  description = "Bucket ARN by purpose: documents."
  value       = { documents = aws_s3_bucket.documents.arn }
}
