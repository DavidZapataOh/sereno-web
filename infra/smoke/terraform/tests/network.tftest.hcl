mock_provider "aws" {
  # Filled only when the configuration leaves key_name unset; any configured key pair wins and fails no_ssh_key_pair.
  mock_resource "aws_instance" {
    defaults = {
      key_name = null
    }
  }
}

# Never used here: every Temporal Cloud object is off, but the provider is configured anyway.
mock_provider "temporalcloud" {}

variables {
  staging_account_id = "111111111111"
  enable_host        = true
}

run "no_nat_and_no_interface_endpoints" {
  command = apply

  assert {
    condition = aws_vpc_endpoint.s3.vpc_endpoint_type == "Gateway" && alltrue([
      for r in concat(tolist(aws_route_table.public.route), tolist(aws_route_table.db.route)) :
      r.nat_gateway_id == null || r.nat_gateway_id == ""
    ])
    error_message = "The only VPC endpoint must be the S3 gateway endpoint, and no route may go through a NAT gateway."
  }
}

run "single_public_subnet_one_az" {
  command = apply

  assert {
    condition     = aws_subnet.public.availability_zone == "us-east-1a" && aws_subnet.public.map_public_ip_on_launch
    error_message = "The public subnet must be in us-east-1a and assign public IPs on launch."
  }
}

run "db_subnets_have_no_internet_route" {
  command = apply

  assert {
    condition = length(aws_route_table.db.route) == 0 && length(distinct([for s in aws_subnet.db : s.availability_zone])) == 2 && alltrue([
      for a in aws_route_table_association.db : a.route_table_id == aws_route_table.db.id
    ]) && alltrue([for s in aws_subnet.db : !s.map_public_ip_on_launch])
    error_message = "The database subnets must span two AZs, use a route table with no routes, and assign no public IPs."
  }
}

run "host_has_no_ingress" {
  command = apply

  assert {
    condition     = length(aws_security_group.host.ingress) == 0
    error_message = "The host security group must have no ingress rules."
  }
}

run "host_requires_imdsv2" {
  command = apply

  assert {
    condition     = aws_instance.host[0].metadata_options[0].http_tokens == "required" && aws_instance.host[0].metadata_options[0].http_put_response_hop_limit == 1
    error_message = "The host must require IMDSv2 with a hop limit of 1."
  }
}

run "host_has_enclaves_and_launch_shape" {
  command = apply

  assert {
    condition     = aws_instance.host[0].enclave_options[0].enabled && aws_instance.host[0].instance_type == "m7g.large"
    error_message = "The host must be an m7g.large with Nitro Enclaves enabled."
  }
}

run "no_ssh_key_pair" {
  command = apply

  assert {
    condition     = aws_instance.host[0].key_name == null
    error_message = "The host must not have an SSH key pair; access is through SSM only."
  }
}
