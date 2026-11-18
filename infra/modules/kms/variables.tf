variable "env" {
  description = "Stack the keys belong to."
  type        = string

  validation {
    condition     = contains(["prod", "staging"], var.env)
    error_message = "env must be prod or staging."
  }
}

variable "break_glass_role_arn" {
  description = "Only role allowed to disable or schedule deletion of a prod key."
  type        = string
  default     = null

  validation {
    condition     = var.env != "prod" || var.break_glass_role_arn != null
    error_message = "break_glass_role_arn is required in prod."
  }
}

variable "replicate" {
  description = "Make the db, objects and keystore keys Multi-Region and replicate them to the recovery region."
  type        = bool
}
