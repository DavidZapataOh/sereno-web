locals {
  # Both zones offer m7g.large and db.t4g.micro in the staging account (describe-instance-type-offerings, 2026-11-17).
  host_az = "us-east-1a"
  # RDS requires a subnet group spanning two zones even for a single-AZ instance.
  db_subnets = {
    "us-east-1a" = "10.60.10.0/24"
    "us-east-1b" = "10.60.11.0/24"
  }
}

resource "aws_vpc" "this" {
  cidr_block           = "10.60.0.0/16"
  enable_dns_support   = true
  enable_dns_hostnames = true

  tags = {
    Name = "smoke"
  }
}

resource "aws_internet_gateway" "this" {
  vpc_id = aws_vpc.this.id

  tags = {
    Name = "smoke"
  }
}

# The host reaches SSM, KMS, Secrets Manager and Temporal Cloud on their public endpoints: no NAT, no interface endpoints.
resource "aws_subnet" "public" {
  vpc_id                  = aws_vpc.this.id
  cidr_block              = "10.60.0.0/24"
  availability_zone       = local.host_az
  map_public_ip_on_launch = true

  tags = {
    Name = "smoke-public"
  }
}

resource "aws_route_table" "public" {
  vpc_id = aws_vpc.this.id

  route {
    cidr_block = "0.0.0.0/0"
    gateway_id = aws_internet_gateway.this.id
  }

  tags = {
    Name = "smoke-public"
  }
}

resource "aws_route_table_association" "public" {
  subnet_id      = aws_subnet.public.id
  route_table_id = aws_route_table.public.id
}

resource "aws_subnet" "db" {
  for_each = local.db_subnets

  vpc_id                  = aws_vpc.this.id
  cidr_block              = each.value
  availability_zone       = each.key
  map_public_ip_on_launch = false

  tags = {
    Name = "smoke-db-${each.key}"
  }
}

resource "aws_route_table" "db" {
  vpc_id = aws_vpc.this.id
  # Managed as empty: Terraform removes any route added outside this configuration.
  route = []

  tags = {
    Name = "smoke-db"
  }
}

resource "aws_route_table_association" "db" {
  for_each = aws_subnet.db

  subnet_id      = each.value.id
  route_table_id = aws_route_table.db.id
}

resource "aws_vpc_endpoint" "s3" {
  vpc_id            = aws_vpc.this.id
  service_name      = "com.amazonaws.us-east-1.s3"
  vpc_endpoint_type = "Gateway"
  route_table_ids   = [aws_route_table.public.id]

  tags = {
    Name = "smoke-s3"
  }
}

# Rules stay inline so that no separate ingress rule resource can attach to this group.
resource "aws_security_group" "host" {
  name        = "smoke-host"
  description = "Nitro Enclaves parent: no ingress, egress only to public AWS endpoints, Temporal Cloud and the database."
  vpc_id      = aws_vpc.this.id

  ingress = []

  egress {
    description = "HTTPS to SSM, KMS, Secrets Manager, S3 and package registries"
    protocol    = "tcp"
    from_port   = 443
    to_port     = 443
    cidr_blocks = ["0.0.0.0/0"]
  }

  egress {
    description = "Temporal Cloud gRPC"
    protocol    = "tcp"
    from_port   = 7233
    to_port     = 7233
    cidr_blocks = ["0.0.0.0/0"]
  }

  egress {
    description = "PostgreSQL in the database subnets"
    protocol    = "tcp"
    from_port   = 5432
    to_port     = 5432
    cidr_blocks = values(local.db_subnets)
  }

  tags = {
    Name = "smoke-host"
  }
}
