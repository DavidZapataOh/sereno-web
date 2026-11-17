mock_provider "aws" {
  # Filled only when the configuration leaves key_name unset; any configured key pair wins and fails targets_have_no_key_pair.
  mock_resource "aws_instance" {
    defaults = {
      key_name = null
    }
  }
}

# Never used here: every Temporal Cloud object is off, but the provider is configured anyway.
mock_provider "temporalcloud" {}

variables {
  staging_account_id     = "111111111111"
  enable_latency_targets = true
}

run "targets_allow_only_icmp_echo_ingress" {
  command = apply

  assert {
    condition = length(aws_vpc_security_group_ingress_rule.latency_echo) == 2 && alltrue([
      for r in aws_vpc_security_group_ingress_rule.latency_echo :
      r.ip_protocol == "icmp" && r.from_port == 8 && r.to_port == 0 && r.cidr_ipv4 == "0.0.0.0/0"
    ])
    error_message = "Each target may accept only ICMP echo-request (type 8, code 0) from 0.0.0.0/0."
  }

  assert {
    condition = alltrue([
      for k, sg in aws_security_group.latency :
      length(sg.ingress) == 0 && length(sg.egress) == 0 && aws_vpc_security_group_ingress_rule.latency_echo[k].security_group_id == sg.id
    ])
    error_message = "The target security groups must have no inline rules; the echo rule is their only rule."
  }
}

run "one_target_per_region" {
  command = apply

  assert {
    condition     = toset(keys(local.latency_targets)) == toset(["us-east-1", "sa-east-1"]) && alltrue([for k, i in aws_instance.latency : i.region == k])
    error_message = "There must be exactly one target in us-east-1 and one in sa-east-1, each in its own region."
  }

  assert {
    condition     = output.latency_targets == { for k, i in aws_instance.latency : k => i.public_ip }
    error_message = "latency_targets must map each region to its target's public IPv4."
  }
}

run "targets_are_nano" {
  command = apply

  assert {
    condition = alltrue([
      for i in aws_instance.latency :
      i.instance_type == "t4g.nano" && i.root_block_device[0].volume_type == "gp3" && i.root_block_device[0].volume_size == 8 && i.root_block_device[0].encrypted
    ])
    error_message = "Each target must be a t4g.nano with an encrypted 8 GB gp3 root volume."
  }
}

run "targets_require_imdsv2" {
  command = apply

  assert {
    condition = alltrue([
      for i in aws_instance.latency :
      i.metadata_options[0].http_tokens == "required" && i.metadata_options[0].http_put_response_hop_limit == 1
    ])
    error_message = "Each target must require IMDSv2 with a hop limit of 1."
  }
}

run "targets_have_no_key_pair" {
  command = apply

  assert {
    condition     = alltrue([for i in aws_instance.latency : i.key_name == null])
    error_message = "The targets must not have an SSH key pair."
  }
}

run "targets_are_named_for_teardown" {
  command = apply

  assert {
    condition = alltrue(flatten([
      for k in keys(aws_instance.latency) : [
        startswith(aws_vpc.latency[k].tags.Name, "smoke-latency"),
        startswith(aws_subnet.latency[k].tags.Name, "smoke-latency"),
        startswith(aws_internet_gateway.latency[k].tags.Name, "smoke-latency"),
        startswith(aws_route_table.latency[k].tags.Name, "smoke-latency"),
        startswith(aws_security_group.latency[k].tags.Name, "smoke-latency"),
        startswith(aws_instance.latency[k].tags.Name, "smoke-latency"),
        startswith(aws_instance.latency[k].root_block_device[0].tags.Name, "smoke-latency"),
      ]
    ]))
    error_message = "Every latency resource must carry a Name starting with smoke-latency so assert-empty.sh can account for it."
  }
}

run "targets_off_by_default" {
  command = apply

  variables {
    enable_latency_targets = false
  }

  assert {
    condition     = length(aws_instance.latency) == 0 && length(aws_vpc.latency) == 0 && output.latency_targets == {}
    error_message = "No latency resource may exist while enable_latency_targets is false."
  }
}
