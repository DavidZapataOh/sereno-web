# Security group rules the network module must never gain; CKV_SERENO_2 must flag each one.
terraform {
  required_version = "1.17.1"

  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "6.71.0"
    }
  }
}

resource "aws_security_group" "host" {
  name        = "fixture-host"
  description = "Fixture host group"
  vpc_id      = "vpc-0a1b2c3d4e5f60001"

  ingress {
    description = "HTTP"
    protocol    = "tcp"
    from_port   = 80
    to_port     = 80
    cidr_blocks = ["0.0.0.0/0"]
  }

  tags = {
    component = "network"
  }
}

resource "aws_default_security_group" "this" {
  vpc_id = "vpc-0a1b2c3d4e5f60001"

  egress {
    protocol    = "-1"
    from_port   = 0
    to_port     = 0
    cidr_blocks = ["0.0.0.0/0"]
  }

  tags = {
    component = "network"
  }
}

resource "aws_vpc_security_group_ingress_rule" "host_https" {
  security_group_id = aws_security_group.host.id
  description       = "HTTPS API"
  ip_protocol       = "tcp"
  from_port         = 443
  to_port           = 443
  cidr_ipv4         = "0.0.0.0/0"

  tags = {
    component = "network"
  }
}

resource "aws_vpc_security_group_ingress_rule" "host_http" {
  security_group_id = aws_security_group.host.id
  description       = "HTTP"
  ip_protocol       = "tcp"
  from_port         = 80
  to_port           = 80
  cidr_ipv4         = "0.0.0.0/0"

  tags = {
    component = "network"
  }
}

resource "aws_vpc_security_group_egress_rule" "host_ssh" {
  security_group_id = aws_security_group.host.id
  description       = "SSH"
  ip_protocol       = "tcp"
  from_port         = 22
  to_port           = 22
  cidr_ipv4         = "0.0.0.0/0"

  tags = {
    component = "network"
  }
}

resource "aws_security_group_rule" "legacy" {
  security_group_id = aws_security_group.host.id
  description       = "Legacy rule"
  type              = "ingress"
  protocol          = "tcp"
  from_port         = 8080
  to_port           = 8080
  cidr_blocks       = ["0.0.0.0/0"]
}
