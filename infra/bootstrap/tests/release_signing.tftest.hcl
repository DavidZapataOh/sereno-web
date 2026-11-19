# The public key is read once the key exists, so this file applies against a mock provider whose values
# are generated at apply, unlike bootstrap.tftest.hcl's plan-time mocks.
mock_provider "aws" {
  mock_data "aws_caller_identity" {
    defaults = {
      account_id = "111111111111"
      arn        = "arn:aws:iam::111111111111:user/founder"
    }
  }

  mock_data "aws_region" {
    defaults = {
      region = "us-east-1"
    }
  }

  mock_resource "aws_kms_key" {
    defaults = {
      arn    = "arn:aws:kms:us-east-1:111111111111:key/1234abcd-12ab-34cd-56ef-1234567890ab"
      key_id = "1234abcd-12ab-34cd-56ef-1234567890ab"
    }
  }

  mock_resource "aws_iam_openid_connect_provider" {
    defaults = {
      arn = "arn:aws:iam::111111111111:oidc-provider/token.actions.githubusercontent.com"
    }
  }

  mock_data "aws_kms_public_key" {
    defaults = {
      public_key_pem = "-----BEGIN PUBLIC KEY-----\nMFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE\n-----END PUBLIC KEY-----\n"
    }
  }
}

run "publishes_only_the_public_key" {
  variables {
    env = "staging"
  }

  assert {
    condition     = aws_ssm_parameter.release_signing_public_key[0].value == "-----BEGIN PUBLIC KEY-----\nMFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE\n-----END PUBLIC KEY-----\n"
    error_message = "The SSM parameter holds the release key's public key as KMS returns it, in PEM."
  }

  assert {
    condition     = data.aws_kms_public_key.release_signing[0].key_id == aws_kms_alias.release_signing[0].name && aws_kms_alias.release_signing[0].target_key_id == aws_kms_key.release_signing[0].key_id
    error_message = "The published public key is the release key's."
  }
}
