variable "repository" {
  description = "Repository as it appears in the OIDC sub claim. The repository uses immutable subject claims, so this is owner@owner_id/name@repository_id (GET /repos/{owner}/{repo}/actions/oidc/customization/sub returns it as sub_claim_prefix)."
  type        = string

  # https://docs.github.com/en/actions/reference/security/oidc#immutable-subject-claims
  validation {
    condition     = can(regex("^[A-Za-z0-9-]+@[0-9]+/[A-Za-z0-9._-]+@[0-9]+$", var.repository))
    error_message = "repository must be owner@owner_id/name@repository_id."
  }
}

variable "roles" {
  description = "CI roles by name: OIDC subjects after repo:<repository>: (exact, no wildcards), optional workflows (path@ref inside the repository, matched against job_workflow_ref), managed policies, an optional inline policy (JSON), state access (none; read: read the state and write only lock files; write: read and write the state), and optional session hours (1 by default)."
  type = map(object({
    subjects     = list(string)
    workflows    = optional(list(string), [])
    policy_arns  = list(string)
    policy       = optional(string)
    state_access = string
    # How long one session's credentials last; IAM allows 1 to 12 hours.
    max_session_hours = optional(number, 1)
  }))

  validation {
    condition = alltrue([
      for role in values(var.roles) :
      length(role.subjects) > 0 && alltrue([for s in role.subjects : length(regexall("[*?]", s)) == 0 && s != ""])
    ])
    error_message = "Each role needs at least one subject, and subjects are exact: no * or ? wildcards."
  }

  validation {
    condition = alltrue(flatten([
      for role in values(var.roles) : [for w in role.workflows : can(regex("^\\.github/workflows/[A-Za-z0-9._-]+\\.ya?ml@refs/heads/[A-Za-z0-9._/-]+$", w))]
    ]))
    error_message = "Workflows are exact .github/workflows/<file>.yml@refs/heads/<branch> paths: no wildcards."
  }

  validation {
    condition     = alltrue([for role in values(var.roles) : role.max_session_hours >= 1 && role.max_session_hours <= 12 && floor(role.max_session_hours) == role.max_session_hours])
    error_message = "max_session_hours must be a whole number of hours from 1 to 12."
  }

  validation {
    condition     = alltrue([for role in values(var.roles) : contains(["none", "read", "write"], role.state_access)])
    error_message = "state_access must be none, read or write."
  }
}

variable "state_bucket_arn" {
  description = "ARN of the Terraform state bucket of the account."
  type        = string

  validation {
    condition     = startswith(var.state_bucket_arn, "arn:aws:s3:::")
    error_message = "state_bucket_arn must be an S3 bucket ARN."
  }
}
