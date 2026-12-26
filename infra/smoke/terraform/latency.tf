# Ping targets for the RIPE Atlas measurement from Colombia: one per candidate region, each in its own VPC.
# Provider 6.x places a resource in another region through its `region` argument, under the same assume_role.
# https://registry.terraform.io/providers/hashicorp/aws/6.71.0/docs/guides/enhanced-region-support
locals {
  # t4g.nano is offered in both zones in the staging account (describe-instance-type-offerings, 2026-11-17).
  latency_regions = var.enable_latency_targets ? {
    "us-east-1" = { az = "us-east-1a", cidr = "10.61.0.0/24" }
    "sa-east-1" = { az = "sa-east-1a", cidr = "10.62.0.0/24" }
  } : {}

  latency_targets = { for region, instance in aws_instance.latency : region => instance.public_ip }
}

data "aws_ssm_parameter" "latency_al2023_minimal_arm64" {
  for_each = local.latency_regions

  region = each.key
  name   = "/aws/service/ami-amazon-linux-latest/al2023-ami-minimal-kernel-default-arm64"
}

resource "aws_vpc" "latency" {
  for_each = local.latency_regions

  region     = each.key
  cidr_block = each.value.cidr

  tags = {
    Name = "smoke-latency-${each.key}"
  }
}

resource "aws_internet_gateway" "latency" {
  for_each = local.latency_regions

  region = each.key
  vpc_id = aws_vpc.latency[each.key].id

  tags = {
    Name = "smoke-latency-${each.key}"
  }
}

resource "aws_subnet" "latency" {
  for_each = local.latency_regions

  region            = each.key
  vpc_id            = aws_vpc.latency[each.key].id
  cidr_block        = each.value.cidr
  availability_zone = each.value.az

  tags = {
    Name = "smoke-latency-${each.key}"
  }
}

resource "aws_route_table" "latency" {
  for_each = local.latency_regions

  region = each.key
  vpc_id = aws_vpc.latency[each.key].id

  route {
    cidr_block = "0.0.0.0/0"
    gateway_id = aws_internet_gateway.latency[each.key].id
  }

  tags = {
    Name = "smoke-latency-${each.key}"
  }
}

resource "aws_route_table_association" "latency" {
  for_each = local.latency_regions

  region         = each.key
  subnet_id      = aws_subnet.latency[each.key].id
  route_table_id = aws_route_table.latency[each.key].id
}

# Terraform drops the default allow-all egress rule, so the echo rule below is the group's only rule;
# echo replies leave as return traffic of that allowed flow.
resource "aws_security_group" "latency" {
  for_each = local.latency_regions

  region      = each.key
  name        = "smoke-latency"
  description = "Latency target: ICMP echo-request in, nothing else."
  vpc_id      = aws_vpc.latency[each.key].id

  tags = {
    Name = "smoke-latency-${each.key}"
  }
}

# RIPE Atlas probes in Colombia must reach the target from any address.
resource "aws_vpc_security_group_ingress_rule" "latency_echo" {
  for_each = local.latency_regions

  region            = each.key
  security_group_id = aws_security_group.latency[each.key].id
  description       = "ICMP echo-request from RIPE Atlas probes"
  ip_protocol       = "icmp"
  from_port         = 8
  to_port           = 0
  cidr_ipv4         = "0.0.0.0/0"

  tags = {
    Name = "smoke-latency-${each.key}"
  }
}

resource "aws_instance" "latency" {
  for_each = local.latency_regions

  region                      = each.key
  ami                         = data.aws_ssm_parameter.latency_al2023_minimal_arm64[each.key].insecure_value
  instance_type               = "t4g.nano"
  subnet_id                   = aws_subnet.latency[each.key].id
  vpc_security_group_ids      = [aws_security_group.latency[each.key].id]
  associate_public_ip_address = true

  metadata_options {
    http_endpoint               = "enabled"
    http_tokens                 = "required"
    http_put_response_hop_limit = 1
  }

  root_block_device {
    volume_type = "gp3"
    volume_size = 8
    encrypted   = true

    tags = {
      Name = "smoke-latency-${each.key}"
    }
  }

  # The kernel answers echo requests; no daemon needs to listen.
  user_data = <<-EOF
    #!/bin/bash
    systemctl disable --now sshd.service
  EOF

  tags = {
    Name = "smoke-latency-${each.key}"
  }

  lifecycle {
    # A newer AMI must not replace a target, and change its address, in the middle of the measurement.
    ignore_changes = [ami]
  }

  depends_on = [aws_route_table_association.latency]
}
