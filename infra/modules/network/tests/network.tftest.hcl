mock_provider "aws" {}

override_data {
  target          = data.aws_region.current
  override_during = plan
  values = {
    region = "us-east-1"
  }
}

override_resource {
  target          = aws_security_group.host
  override_during = plan
  values = {
    id = "sg-0a1b2c3d4e5f60001"
  }
}

override_resource {
  target          = aws_security_group.db
  override_during = plan
  values = {
    id = "sg-0a1b2c3d4e5f60002"
  }
}

variables {
  env   = "staging"
  stack = "staging"
  cidr  = "10.60.0.0/16"
}

run "single_public_subnet_one_az" {
  command = plan

  assert {
    condition     = aws_subnet.public.availability_zone == "us-east-1a" && !aws_subnet.public.map_public_ip_on_launch
    error_message = "The public subnet must be in var.az and must not assign addresses on launch."
  }

  assert {
    condition     = [for r in aws_route_table.public.route : r.cidr_block] == ["0.0.0.0/0"]
    error_message = "The public route table must have exactly the default route."
  }

  assert {
    condition     = output.az == "us-east-1a"
    error_message = "The module must expose the host zone."
  }
}

run "db_subnets_two_azs_no_internet_route" {
  command = plan

  assert {
    condition     = length(aws_subnet.db) == 2 && length(distinct([for s in aws_subnet.db : s.availability_zone])) == 2
    error_message = "There must be two database subnets in different zones."
  }

  assert {
    condition     = length(aws_route_table.db.route) == 0
    error_message = "The database route table must have no routes beyond the local one."
  }
}

run "no_nat_no_interface_endpoints" {
  command = plan

  assert {
    condition     = length(aws_vpc_endpoint.gateway) == 2 && alltrue([for e in aws_vpc_endpoint.gateway : e.vpc_endpoint_type == "Gateway"])
    error_message = "Only gateway endpoints are allowed."
  }

  assert {
    condition     = sort([for e in aws_vpc_endpoint.gateway : e.service_name]) == tolist(["com.amazonaws.us-east-1.dynamodb", "com.amazonaws.us-east-1.s3"])
    error_message = "The gateway endpoints must be s3 and dynamodb."
  }
}

run "host_ingress_only_tcp_443" {
  command = plan

  assert {
    condition     = aws_vpc_security_group_ingress_rule.host_https.security_group_id == aws_security_group.host.id
    error_message = "The ingress rule must belong to the host group."
  }

  assert {
    condition     = aws_vpc_security_group_ingress_rule.host_https.ip_protocol == "tcp" && aws_vpc_security_group_ingress_rule.host_https.from_port == 443 && aws_vpc_security_group_ingress_rule.host_https.to_port == 443 && aws_vpc_security_group_ingress_rule.host_https.cidr_ipv4 == "0.0.0.0/0"
    error_message = "The only ingress to the host must be tcp 443 from 0.0.0.0/0."
  }
}

run "host_egress_is_scoped" {
  command = plan

  assert {
    condition     = alltrue([for r in [aws_vpc_security_group_egress_rule.host_https, aws_vpc_security_group_egress_rule.host_temporal] : r.ip_protocol == "tcp" && r.cidr_ipv4 == "0.0.0.0/0"]) && aws_vpc_security_group_egress_rule.host_https.to_port == 443 && aws_vpc_security_group_egress_rule.host_temporal.to_port == 7233
    error_message = "Egress to the internet must be tcp 443 and 7233 only."
  }

  assert {
    condition     = aws_vpc_security_group_egress_rule.host_postgres.from_port == 5432 && aws_vpc_security_group_egress_rule.host_postgres.to_port == 5432 && aws_vpc_security_group_egress_rule.host_postgres.referenced_security_group_id == aws_security_group.db.id
    error_message = "Database egress must be tcp 5432 to the database group only."
  }
}

run "db_ingress_only_from_host" {
  command = plan

  assert {
    condition     = aws_vpc_security_group_ingress_rule.db_postgres.security_group_id == aws_security_group.db.id && aws_vpc_security_group_ingress_rule.db_postgres.from_port == 5432 && aws_vpc_security_group_ingress_rule.db_postgres.to_port == 5432 && aws_vpc_security_group_ingress_rule.db_postgres.referenced_security_group_id == aws_security_group.host.id
    error_message = "The only ingress to the database must be 5432 from the host group."
  }
}

run "zones_follow_the_region" {
  command = plan

  override_data {
    target          = data.aws_region.current
    override_during = plan
    values = {
      region = "us-east-2"
    }
  }

  variables {
    az     = "us-east-2a"
    db_azs = ["us-east-2a", "us-east-2b"]
  }

  assert {
    condition     = aws_subnet.public.availability_zone == "us-east-2a" && sort([for s in aws_subnet.db : s.availability_zone]) == tolist(["us-east-2a", "us-east-2b"])
    error_message = "The subnets must sit in the zones given for the region."
  }

  assert {
    condition     = aws_vpc_endpoint.gateway["s3"].service_name == "com.amazonaws.us-east-2.s3"
    error_message = "The gateway endpoints must be the region's."
  }
}

run "rejects_zones_of_another_region" {
  command = plan

  override_data {
    target          = data.aws_region.current
    override_during = plan
    values = {
      region = "us-east-2"
    }
  }

  expect_failures = [aws_subnet.public]
}
