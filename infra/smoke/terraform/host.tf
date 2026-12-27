data "aws_ssm_parameter" "al2023_arm64" {
  count = var.enable_host ? 1 : 0

  name = "/aws/service/ami-amazon-linux-latest/al2023-ami-kernel-default-arm64"
}

resource "aws_iam_role" "host" {
  count = var.enable_host ? 1 : 0

  name = "smoke-host"
  assume_role_policy = jsonencode({
    Version = "2012-10-17"
    Statement = [{
      Effect    = "Allow"
      Principal = { Service = "ec2.amazonaws.com" }
      Action    = "sts:AssumeRole"
    }]
  })
}

resource "aws_iam_role_policy_attachment" "host_ssm" {
  count = var.enable_host ? 1 : 0

  role       = aws_iam_role.host[0].name
  policy_arn = "arn:aws:iam::aws:policy/AmazonSSMManagedInstanceCore"
}

resource "aws_iam_role_policy" "host_artifacts" {
  count = var.enable_host ? 1 : 0

  name = "read-artifacts"
  role = aws_iam_role.host[0].id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Effect   = "Allow"
        Action   = "s3:ListBucket"
        Resource = aws_s3_bucket.artifacts.arn
      },
      {
        Effect   = "Allow"
        Action   = "s3:GetObject"
        Resource = "${aws_s3_bucket.artifacts.arn}/*"
      },
    ]
  })
}

resource "aws_iam_instance_profile" "host" {
  count = var.enable_host ? 1 : 0

  name = "smoke-host"
  role = aws_iam_role.host[0].name
}

resource "aws_instance" "host" {
  count = var.enable_host ? 1 : 0

  ami                         = data.aws_ssm_parameter.al2023_arm64[0].insecure_value
  instance_type               = "t4g.small"
  subnet_id                   = aws_subnet.public.id
  vpc_security_group_ids      = [aws_security_group.host.id]
  iam_instance_profile        = aws_iam_instance_profile.host[0].name
  associate_public_ip_address = true

  metadata_options {
    http_endpoint               = "enabled"
    http_tokens                 = "required"
    http_put_response_hop_limit = 1
  }

  root_block_device {
    volume_type = "gp3"
    volume_size = 30
    encrypted   = true
  }

  user_data_replace_on_change = true
  user_data                   = <<-EOF
    #!/bin/bash
    set -euo pipefail
    dnf install -y docker
    systemctl enable --now docker
  EOF

  tags = {
    Name = "smoke-host"
  }

  lifecycle {
    # A newer AMI must not replace a running host in the middle of a check.
    ignore_changes = [ami]
  }

  depends_on = [aws_iam_role_policy_attachment.host_ssm, aws_route_table_association.public]
}
