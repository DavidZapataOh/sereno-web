mock_provider "aws" {}

mock_provider "aws" {
  alias = "recovery"
}

variables {
  env                  = "prod"
  break_glass_role_arn = "arn:aws:iam::111111111111:role/break-glass"
  replicate            = true
}

run "three_keys_by_purpose_rotate" {
  command = plan

  assert {
    condition     = sort(keys(aws_kms_key.this)) == tolist(["db", "keystore", "objects"])
    error_message = "There must be exactly one key per purpose: db, keystore and objects."
  }

  assert {
    condition     = alltrue([for k in aws_kms_key.this : k.enable_key_rotation && k.deletion_window_in_days == 30])
    error_message = "Every prod key must rotate automatically and have a 30-day deletion window."
  }
}

run "every_key_is_multi_region" {
  command = plan

  assert {
    condition     = alltrue([for k in aws_kms_key.this : k.multi_region])
    error_message = "Every prod key must be Multi-Region, so the recovery region can decrypt the copies."
  }

  assert {
    condition     = sort(keys(aws_kms_replica_key.this)) == tolist(["db", "keystore", "objects"])
    error_message = "The db, objects and keystore keys must each have a replica in the recovery region."
  }
}

run "staging_has_no_replicas_short_window_no_deny" {
  command = plan

  variables {
    env                  = "staging"
    break_glass_role_arn = null
    replicate            = false
  }

  assert {
    condition     = length(aws_kms_replica_key.this) == 0 && alltrue([for k in aws_kms_key.this : k.deletion_window_in_days == 7])
    error_message = "Staging keys must have no replicas and a 7-day deletion window."
  }

  assert {
    condition     = alltrue([for s in jsondecode(aws_kms_key.this["db"].policy).Statement : s.Effect == "Allow"])
    error_message = "Staging key policies must not deny deletion: staging keys are scheduled for deletion at the end of each session."
  }
}

run "prod_denies_key_deletion_except_break_glass" {
  command = plan

  assert {
    condition = anytrue([
      for s in jsondecode(aws_kms_key.this["db"].policy).Statement :
      s.Effect == "Deny" &&
      contains(s.Action, "kms:ScheduleKeyDeletion") &&
      contains(s.Action, "kms:DisableKey") &&
      s.Condition.ArnNotEquals["aws:PrincipalArn"] == var.break_glass_role_arn
    ])
    error_message = "The prod key policy must deny key deletion and disabling to every principal except the break-glass role."
  }
}

run "prod_requires_break_glass" {
  command = plan

  variables {
    break_glass_role_arn = null
  }

  expect_failures = [var.break_glass_role_arn]
}

# Aliases do not replicate, so each replica gets its own: the recovery region finds its keys by name.
run "replicas_carry_the_aliases" {
  command = plan

  assert {
    condition     = { for p, a in aws_kms_alias.recovery : p => a.name } == { db = "alias/sereno/db", keystore = "alias/sereno/keystore", objects = "alias/sereno/objects" }
    error_message = "Each replica must carry alias/sereno/<purpose> in the recovery region."
  }
}

run "no_recovery_aliases_without_replicas" {
  command = plan

  variables {
    env       = "staging"
    replicate = false
  }

  assert {
    condition     = length(aws_kms_alias.recovery) == 0
    error_message = "Unreplicated keys have nothing to alias in the recovery region."
  }
}
