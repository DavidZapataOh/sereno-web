"""CKV_SERENO_1: no secret value may be written into the Terraform state.

Secret values are put into Secrets Manager by the operator or by the rotation
function, so the state (and anyone who can read it) never holds them.
Write-only arguments such as ``secret_string_wo`` are never stored and pass.
"""

from checkov.common.models.enums import CheckCategories, CheckResult
from checkov.terraform.checks.resource.base_resource_check import BaseResourceCheck

# Resources whose only purpose is to hold a secret in their state.
ALWAYS_IN_STATE = ("temporalcloud_apikey", "random_password", "tls_private_key")
STORED_VALUE_ATTRIBUTES = ("secret_string", "secret_binary")


class NoSecretsInState(BaseResourceCheck):
    def __init__(self) -> None:
        super().__init__(
            name="Secret values are never stored in the Terraform state",
            id="CKV_SERENO_1",
            categories=[CheckCategories.SECRETS],
            supported_resources=["aws_secretsmanager_secret_version", *ALWAYS_IN_STATE],
        )

    def scan_resource_conf(self, conf: dict) -> CheckResult:
        if self.entity_type in ALWAYS_IN_STATE:
            self.evaluated_keys = []
            return CheckResult.FAILED
        self.evaluated_keys = list(STORED_VALUE_ATTRIBUTES)
        if any(attribute in conf for attribute in STORED_VALUE_ATTRIBUTES):
            return CheckResult.FAILED
        return CheckResult.PASSED


check = NoSecretsInState()
