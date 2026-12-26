variable "env" {
  description = "Environment: prod or staging. Sets the history retention and the namespace's delete protection."
  type        = string

  validation {
    condition     = contains(["prod", "staging"], var.env)
    error_message = "env must be prod or staging."
  }
}

variable "stack" {
  description = "Stack name; the namespace is sereno-<stack>."
  type        = string
}

variable "region" {
  description = "Temporal Cloud region of the namespace."
  type        = string
  default     = "aws-us-east-1"
}
