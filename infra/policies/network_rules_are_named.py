"""CKV_SERENO_2: the network module opens only the ports ADR 0011 names.

Terraform cannot prove under a mocked plan that no other rule exists, so this
check fails on any security group rule in modules/network that is not one of
the named rules, and on any inline ingress or egress block there. Adding a
rule means changing this list in the same review.
"""

from checkov.common.models.enums import CheckCategories, CheckResult
from checkov.terraform.checks.resource.base_resource_check import BaseResourceCheck

NETWORK_MODULE = "modules/network/"
NAMED_RULES = {
    "aws_vpc_security_group_ingress_rule.host_https",
    "aws_vpc_security_group_egress_rule.host_https",
    "aws_vpc_security_group_egress_rule.host_temporal",
    "aws_vpc_security_group_egress_rule.host_postgres",
    "aws_vpc_security_group_ingress_rule.db_postgres",
}
RULE_TYPES = (
    "aws_vpc_security_group_ingress_rule",
    "aws_vpc_security_group_egress_rule",
    "aws_security_group_rule",
)
GROUP_TYPES = ("aws_security_group", "aws_default_security_group")


class NetworkRulesAreNamed(BaseResourceCheck):
    def __init__(self) -> None:
        super().__init__(
            name="The network module has only its named security group rules and no inline rules",
            id="CKV_SERENO_2",
            categories=[CheckCategories.NETWORKING],
            supported_resources=[*RULE_TYPES, *GROUP_TYPES],
        )

    def scan_resource_conf(self, conf: dict) -> CheckResult:
        scanned_file = self.entity_path.split(":", 1)[0]
        if NETWORK_MODULE not in scanned_file:
            return CheckResult.UNKNOWN

        if self.entity_type in GROUP_TYPES:
            self.evaluated_keys = ["ingress", "egress"]
            if "ingress" in conf or "egress" in conf:
                return CheckResult.FAILED
            return CheckResult.PASSED

        self.evaluated_keys = []
        # Inside a module call the address is prefixed with module.<name>.
        address = ".".join(conf["__address__"].split(".")[-2:])
        return CheckResult.PASSED if address in NAMED_RULES else CheckResult.FAILED


check = NetworkRulesAreNamed()
