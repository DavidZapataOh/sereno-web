//! The event Secrets Manager sends to a rotation function.
//! <https://docs.aws.amazon.com/secretsmanager/latest/userguide/rotate-secrets_lambda-functions.html>

use serde::Deserialize;

#[expect(
    clippy::enum_variant_names,
    reason = "the step names Secrets Manager sends"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RotationStep {
    CreateSecret,
    SetSecret,
    TestSecret,
    FinishSecret,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct RotationEvent {
    pub step: RotationStep,
    pub secret_id: String,
    pub client_request_token: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_secrets_manager_event() {
        let event: RotationEvent = serde_json::from_str(
            r#"{"Step":"createSecret","SecretId":"arn:aws:secretsmanager:us-east-1:111122223333:secret:sereno/prod/temporal/api-key-AbCdEf","ClientRequestToken":"0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0","RotationToken":"7a6b5c4d"}"#,
        )
        .unwrap();
        assert_eq!(event.step, RotationStep::CreateSecret);
        assert_eq!(
            event.secret_id,
            "arn:aws:secretsmanager:us-east-1:111122223333:secret:sereno/prod/temporal/api-key-AbCdEf"
        );
        assert_eq!(
            event.client_request_token,
            "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0"
        );

        let unknown = serde_json::from_str::<RotationEvent>(
            r#"{"Step":"unknown","SecretId":"arn","ClientRequestToken":"t"}"#,
        );
        assert!(unknown.is_err());
    }
}
