terraform {
  required_version = "1.17.1"

  required_providers {
    grafana = {
      source  = "grafana/grafana"
      version = "= 4.53.0"
    }
  }
}
