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
# Grafana keeps these credentials in the state; the objects that need them are created by scripts under
# infra/scripts instead (the provider has no write-only arguments for them).
GRAFANA_CREDENTIALS = {
    "grafana_connections_metrics_endpoint_scrape_job": ("authentication_bearer_token", "authentication_basic_password"),
    "grafana_contact_point": ("authorization_credentials", "basic_auth_password"),
}


class NoSecretsInState(BaseResourceCheck):
    def __init__(self) -> None:
        super().__init__(
            name="Secret values are never stored in the Terraform state",
            id="CKV_SERENO_1",
            categories=[CheckCategories.SECRETS],
            supported_resources=["aws_secretsmanager_secret_version", *ALWAYS_IN_STATE, *GRAFANA_CREDENTIALS],
        )

    def scan_resource_conf(self, conf: dict) -> CheckResult:
        if self.entity_type in ALWAYS_IN_STATE:
            self.evaluated_keys = []
            return CheckResult.FAILED
        if self.entity_type in GRAFANA_CREDENTIALS:
            return self._scan_grafana(conf, GRAFANA_CREDENTIALS[self.entity_type])
        self.evaluated_keys = list(STORED_VALUE_ATTRIBUTES)
        if any(attribute in conf for attribute in STORED_VALUE_ATTRIBUTES):
            return CheckResult.FAILED
        return CheckResult.PASSED

    def _scan_grafana(self, conf: dict, attributes: tuple) -> CheckResult:
        # Top-level arguments, or arguments of the contact point's integration blocks (webhook, oncall, ...).
        self.evaluated_keys = list(attributes)
        blocks = [conf, *(block for value in conf.values() if isinstance(value, list) for block in value if isinstance(block, dict))]
        if any(attribute in block for block in blocks for attribute in attributes):
            return CheckResult.FAILED
        return CheckResult.PASSED


check = NoSecretsInState()
