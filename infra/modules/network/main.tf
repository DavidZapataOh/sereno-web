locals {
  name = "sereno-${var.stack}"
  # Subnet 0 hosts the server; subnets 10 and up hold the databases.
  db_cidrs = { for i, az in var.db_azs : az => cidrsubnet(var.cidr, 4, 10 + i) }
}

resource "aws_vpc" "this" {
  #checkov:skip=CKV2_AWS_11:GuardDuty analyses the VPC flow logs on its own; keeping a copy would only add cost
  cidr_block           = var.cidr
  enable_dns_support   = true
  enable_dns_hostnames = true

  tags = {
    Name      = local.name
    env       = var.env
    component = "network"
  }
}

# Closed so nothing can attach to the default group by accident.
resource "aws_default_security_group" "this" {
  vpc_id = aws_vpc.this.id

  tags = {
    Name      = "${local.name}-default"
    component = "network"
  }
}

resource "aws_internet_gateway" "this" {
  vpc_id = aws_vpc.this.id

  tags = {
    Name      = local.name
    component = "network"
  }
}

# The host reaches SSM, KMS, Secrets Manager and Temporal Cloud on their public endpoints: no NAT, no interface endpoints.
# The address is the server's Elastic IP, so subnet auto-assignment stays off.
resource "aws_subnet" "public" {
  vpc_id                  = aws_vpc.this.id
  cidr_block              = cidrsubnet(var.cidr, 4, 0)
  availability_zone       = var.az
  map_public_ip_on_launch = false

  tags = {
    Name      = "${local.name}-public"
    component = "network"
  }

  # The zones are variables so the same network runs in the recovery region; they must be that region's.
  lifecycle {
    precondition {
      condition     = alltrue([for zone in concat([var.az], var.db_azs) : startswith(zone, data.aws_region.current.region)])
      error_message = "az and db_azs must be zones of ${data.aws_region.current.region}, the provider's region."
    }
  }
}

resource "aws_route_table" "public" {
  vpc_id = aws_vpc.this.id

  route {
    cidr_block = "0.0.0.0/0"
    gateway_id = aws_internet_gateway.this.id
  }

  tags = {
    Name      = "${local.name}-public"
    component = "network"
  }
}

resource "aws_route_table_association" "public" {
  subnet_id      = aws_subnet.public.id
  route_table_id = aws_route_table.public.id
}

resource "aws_subnet" "db" {
  for_each = local.db_cidrs

  vpc_id                  = aws_vpc.this.id
  cidr_block              = each.value
  availability_zone       = each.key
  map_public_ip_on_launch = false

  tags = {
    Name      = "${local.name}-db-${each.key}"
    component = "network"
  }
}

resource "aws_route_table" "db" {
  vpc_id = aws_vpc.this.id
  # Managed as empty: Terraform removes any route added outside this configuration.
  route = []

  tags = {
    Name      = "${local.name}-db"
    component = "network"
  }
}

resource "aws_route_table_association" "db" {
  for_each = aws_subnet.db

  subnet_id      = each.value.id
  route_table_id = aws_route_table.db.id
}

# Gateway endpoints are free and keep S3 and DynamoDB traffic off the internet path.
# https://docs.aws.amazon.com/vpc/latest/privatelink/gateway-endpoints.html
resource "aws_vpc_endpoint" "gateway" {
  for_each = toset(["s3", "dynamodb"])

  vpc_id            = aws_vpc.this.id
  service_name      = "com.amazonaws.${data.aws_region.current.region}.${each.key}"
  vpc_endpoint_type = "Gateway"
  route_table_ids   = [aws_route_table.public.id, aws_route_table.db.id]

  tags = {
    Name      = "${local.name}-${each.key}"
    component = "network"
  }
}

data "aws_region" "current" {}

# Rules are separate resources, so the groups carry no inline rules.
resource "aws_security_group" "host" {
  #checkov:skip=CKV2_AWS_5:Attached to the instance and the database by the modules that consume the outputs
  name        = "${local.name}-host"
  description = "Nitro Enclaves parent: HTTPS in, egress only to public AWS endpoints, Temporal Cloud and the database."
  vpc_id      = aws_vpc.this.id

  tags = {
    Name      = "${local.name}-host"
    component = "network"
  }
}

resource "aws_security_group" "db" {
  #checkov:skip=CKV2_AWS_5:Attached to the instance and the database by the modules that consume the outputs
  name        = "${local.name}-db"
  description = "PostgreSQL reachable only from the host; no egress."
  vpc_id      = aws_vpc.this.id

  tags = {
    Name      = "${local.name}-db"
    component = "network"
  }
}

resource "aws_vpc_security_group_ingress_rule" "host_https" {
  #checkov:skip=CKV_AWS_260:This is the API's public door: HTTPS on 443 from anywhere, and nothing else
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

resource "aws_vpc_security_group_egress_rule" "host_https" {
  security_group_id = aws_security_group.host.id
  description       = "HTTPS to SSM, KMS, Secrets Manager, S3 and package registries"
  ip_protocol       = "tcp"
  from_port         = 443
  to_port           = 443
  cidr_ipv4         = "0.0.0.0/0"

  tags = {
    component = "network"
  }
}

resource "aws_vpc_security_group_egress_rule" "host_temporal" {
  security_group_id = aws_security_group.host.id
  description       = "Temporal Cloud gRPC"
  ip_protocol       = "tcp"
  from_port         = 7233
  to_port           = 7233
  cidr_ipv4         = "0.0.0.0/0"

  tags = {
    component = "network"
  }
}

resource "aws_vpc_security_group_egress_rule" "host_postgres" {
  security_group_id            = aws_security_group.host.id
  description                  = "PostgreSQL"
  ip_protocol                  = "tcp"
  from_port                    = 5432
  to_port                      = 5432
  referenced_security_group_id = aws_security_group.db.id

  tags = {
    component = "network"
  }
}

resource "aws_vpc_security_group_ingress_rule" "db_postgres" {
  security_group_id            = aws_security_group.db.id
  description                  = "PostgreSQL from the host"
  ip_protocol                  = "tcp"
  from_port                    = 5432
  to_port                      = 5432
  referenced_security_group_id = aws_security_group.host.id

  tags = {
    component = "network"
  }
}
