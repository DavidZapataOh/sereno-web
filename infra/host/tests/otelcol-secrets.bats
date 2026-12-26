#!/usr/bin/env bats
# Runs otelcol-secrets.sh against a fake aws command placed first on PATH.

setup() {
  script="$BATS_TEST_DIRNAME/../otelcol-secrets.sh"
  fakes="$BATS_TEST_TMPDIR/bin"
  export RUNTIME_DIRECTORY="$BATS_TEST_TMPDIR/run"
  export GRAFANA_TOKENS_SECRET_ID="sereno/staging/grafana/tokens"
  export TELEMETRY_KEYS_SECRET_ID="sereno/staging/telemetry/keys"
  export SECRETS="$BATS_TEST_TMPDIR/secrets"
  export CALLS="$BATS_TEST_TMPDIR/calls"
  mkdir -p "$fakes" "$RUNTIME_DIRECTORY" "$SECRETS/sereno/staging/grafana" "$SECRETS/sereno/staging/telemetry"
  : >"$CALLS"

  # aws secretsmanager get-secret-value --secret-id <id> --query SecretString --output text
  cat >"$fakes/aws" <<'EOF'
#!/bin/sh
echo "aws $*" >>"$CALLS"
[ "$1 $2 $3" = "secretsmanager get-secret-value --secret-id" ] || exit 1
[ "$5 $6 $7 $8" = "--query SecretString --output text" ] || exit 1
[ -f "$SECRETS/$4" ] || { echo "ResourceNotFoundException" >&2; exit 254; }
cat "$SECRETS/$4"
EOF
  chmod +x "$fakes/aws"
  PATH="$fakes:$PATH"

  grafana_token="glc_eyJvIjoiMTIzNCIsIm4iOiJjb2xsZWN0b3IiLCJrIjoiYWJjIn0="
  bearer_token="0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
  printf '{"api_token":"%s"}\n' "$grafana_token" >"$SECRETS/$GRAFANA_TOKENS_SECRET_ID"
  printf '{"otlp_bearer_token":"%s"}\n' "$bearer_token" >"$SECRETS/$TELEMETRY_KEYS_SECRET_ID"
}

@test "writes both credentials to the runtime directory, readable by the service only" {
  run bash "$script"

  [ "$status" -eq 0 ]
  [ "$output" = "" ]
  [ "$(cat "$RUNTIME_DIRECTORY/env")" = "$(printf 'GRAFANA_API_TOKEN=%s\nOTLP_BEARER_TOKEN=%s' "$grafana_token" "$bearer_token")" ]
  [ "$(stat -c %a "$RUNTIME_DIRECTORY/env" 2>/dev/null || stat -f %Lp "$RUNTIME_DIRECTORY/env")" = 600 ]
  [ "$(ls "$RUNTIME_DIRECTORY")" = env ]
}

@test "a secret without a value fails and writes nothing" {
  rm "$SECRETS/$TELEMETRY_KEYS_SECRET_ID"

  run bash "$script"

  [ "$status" -ne 0 ]
  [ ! -e "$RUNTIME_DIRECTORY/env" ]
  [[ "$output" != *"$grafana_token"* ]]
}

@test "a missing field fails without printing the secret" {
  printf '{"token":"%s"}\n' "$grafana_token" >"$SECRETS/$GRAFANA_TOKENS_SECRET_ID"

  run bash "$script"

  [ "$status" -ne 0 ]
  [ ! -e "$RUNTIME_DIRECTORY/env" ]
  [[ "$output" == *"api_token"* ]]
  [[ "$output" != *"$grafana_token"* ]]
}

# A newline or a quote would let a value add or change variables in the environment file.
@test "a value outside the token alphabet fails without printing it" {
  printf '{"otlp_bearer_token":"abc\\nGOMEMLIMIT=1"}\n' >"$SECRETS/$TELEMETRY_KEYS_SECRET_ID"

  run bash "$script"

  [ "$status" -ne 0 ]
  [ ! -e "$RUNTIME_DIRECTORY/env" ]
  [[ "$output" != *"GOMEMLIMIT"* ]]
}

@test "an existing file is replaced, never appended to" {
  printf 'OTLP_BEARER_TOKEN=old\n' >"$RUNTIME_DIRECTORY/env"

  run bash "$script"

  [ "$status" -eq 0 ]
  [ "$(grep -c OTLP_BEARER_TOKEN "$RUNTIME_DIRECTORY/env")" -eq 1 ]
  ! grep -q old "$RUNTIME_DIRECTORY/env"
}

@test "reads only the two Collector secrets" {
  run bash "$script"

  [ "$status" -eq 0 ]
  [ "$(cut -d' ' -f5 "$CALLS" | sort | tr '\n' ' ')" = "$GRAFANA_TOKENS_SECRET_ID $TELEMETRY_KEYS_SECRET_ID " ]
}

@test "the unit gives the AWS CLI a home: its dynamic user has no passwd entry to look one up in" {
  grep -Fxq 'Environment=HOME=%t/otelcol' "$BATS_TEST_DIRNAME/../otelcol-secrets.service"
}
