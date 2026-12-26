# Every resource here writes a secret into the Terraform state; CKV_SERENO_1 must flag each one.
terraform {
  required_version = "1.17.1"

  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "6.71.0"
    }
    random = {
      source  = "hashicorp/random"
      version = "3.7.2"
    }
    temporalcloud = {
      source  = "temporalio/temporalcloud"
      version = "1.10.0"
    }
    tls = {
      source  = "hashicorp/tls"
      version = "4.1.0"
    }
    grafana = {
      source  = "grafana/grafana"
      version = "4.53.0"
    }
  }
}

variable "value" {
  description = "A secret value."
  type        = string
  sensitive   = true
}

resource "aws_secretsmanager_secret" "this" {
  name = "fixture"

  tags = {
    component = "fixture"
  }
}

resource "aws_secretsmanager_secret_version" "string" {
  secret_id     = aws_secretsmanager_secret.this.id
  secret_string = var.value
}

resource "aws_secretsmanager_secret_version" "binary" {
  secret_id     = aws_secretsmanager_secret.this.id
  secret_binary = base64encode(var.value)
}

resource "temporalcloud_apikey" "worker" {
  display_name = "fixture"
  owner_type   = "service-account"
  owner_id     = "fixture"
  expiry_time  = "2027-01-01T00:00:00Z"
}

resource "random_password" "db" {
  length = 32
}

resource "tls_private_key" "host" {
  algorithm = "ED25519"
}

resource "grafana_contact_point" "webhook" {
  name = "fixture"

  webhook {
    url                       = "https://example.com/hook"
    authorization_scheme      = "Bearer"
    authorization_credentials = var.value
  }
}

resource "grafana_connections_metrics_endpoint_scrape_job" "temporal" {
  stack_id                    = "1"
  name                        = "fixture"
  enabled                     = true
  authentication_method       = "bearer"
  authentication_bearer_token = var.value
  url                         = "https://example.com/metrics"
}
