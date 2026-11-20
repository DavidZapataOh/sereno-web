variable "env" {
  description = "Stack the network belongs to."
  type        = string

  validation {
    condition     = contains(["prod", "staging"], var.env)
    error_message = "env must be prod or staging."
  }
}

variable "stack" {
  description = "Stack name used in resource names."
  type        = string
}

variable "cidr" {
  description = "VPC CIDR block, at least a /20 so the public and database subnets fit."
  type        = string

  validation {
    condition     = can(cidrhost(var.cidr, 0)) && tonumber(split("/", var.cidr)[1]) <= 20
    error_message = "cidr must be a valid IPv4 block no smaller than a /20."
  }
}

variable "az" {
  description = "Availability zone of the host subnet and, therefore, of the instance; a zone of the provider's region."
  type        = string
  default     = "us-east-1a"
}

variable "db_azs" {
  description = "Zones of the database subnets, in the provider's region; RDS requires two even for a single-AZ instance."
  type        = list(string)
  default     = ["us-east-1a", "us-east-1b"]

  validation {
    condition     = length(distinct(var.db_azs)) == 2
    error_message = "db_azs must list two different zones."
  }
}
