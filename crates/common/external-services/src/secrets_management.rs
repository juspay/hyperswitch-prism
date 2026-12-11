//! Deployment secrets backends, following Hyperswitch's configuration format.

#[cfg(feature = "aws_kms")]
use hyperswitch_masking::PeekInterface;
use hyperswitch_masking::Secret;

#[derive(Debug, Clone, Default, serde::Deserialize, serde::Serialize)]
#[serde(tag = "secrets_manager", rename_all = "snake_case")]
pub enum SecretsManagementConfig {
    #[default]
    NoEncryption,
    #[cfg(feature = "aws_kms")]
    AwsKms { aws_kms: AwsKmsConfig },
}

#[cfg(feature = "aws_kms")]
#[derive(Debug, Clone, Default, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct AwsKmsConfig {
    pub region: String,
    pub key_id: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum SecretsManagementError {
    #[error("Invalid secrets management configuration: {0}")]
    InvalidConfiguration(&'static str),
    #[cfg(feature = "aws_kms")]
    #[error("Failed to decrypt secret")]
    DecryptionFailed(#[source] AwsKmsError),
}

/// A startup-scoped client that can resolve multiple configured secrets.
/// AWS accepts standard base64 KMS ciphertext and uses the SDK credential chain.
#[async_trait::async_trait]
pub trait SecretManagementInterface: Send + Sync {
    async fn get_secret(
        &self,
        input: Secret<String>,
    ) -> Result<Secret<String>, SecretsManagementError>;
}

pub struct NoEncryption;

#[async_trait::async_trait]
impl SecretManagementInterface for NoEncryption {
    async fn get_secret(
        &self,
        input: Secret<String>,
    ) -> Result<Secret<String>, SecretsManagementError> {
        Ok(input)
    }
}

#[cfg(feature = "aws_kms")]
#[async_trait::async_trait]
impl SecretManagementInterface for AwsKmsClient {
    async fn get_secret(
        &self,
        input: Secret<String>,
    ) -> Result<Secret<String>, SecretsManagementError> {
        self.decrypt(input.peek())
            .await
            .map(Secret::new)
            .map_err(SecretsManagementError::DecryptionFailed)
    }
}

impl SecretsManagementConfig {
    /// Construct once at startup and reuse for each deployment secret.
    pub async fn get_secret_management_client(
        &self,
    ) -> Result<Box<dyn SecretManagementInterface>, SecretsManagementError> {
        match self {
            Self::NoEncryption => Ok(Box::new(NoEncryption)),
            #[cfg(feature = "aws_kms")]
            Self::AwsKms { aws_kms } => Ok(Box::new(AwsKmsClient::new(aws_kms).await?)),
        }
    }
}

/// AWS implementation owned by UCS; no dependency on Hyperswitch cloud services.
#[cfg(feature = "aws_kms")]
pub struct AwsKmsClient {
    client: aws_sdk_kms::Client,
    key_id: Option<String>,
}

#[cfg(feature = "aws_kms")]
#[derive(Debug, thiserror::Error)]
pub enum AwsKmsError {
    #[error("Invalid base64 ciphertext")]
    InvalidBase64(#[source] base64::DecodeError),
    #[error("AWS KMS decryption failed")]
    Decrypt(
        #[source] Box<aws_sdk_kms::error::SdkError<aws_sdk_kms::operation::decrypt::DecryptError>>,
    ),
    #[error("AWS KMS returned no plaintext")]
    MissingPlaintext,
    #[error("Decrypted secret is not UTF-8")]
    InvalidUtf8(#[source] std::string::FromUtf8Error),
}

#[cfg(feature = "aws_kms")]
impl AwsKmsClient {
    async fn new(config: &AwsKmsConfig) -> Result<Self, SecretsManagementError> {
        if config.region.trim().is_empty() {
            return Err(SecretsManagementError::InvalidConfiguration(
                "KMS AWS region must not be empty",
            ));
        }
        // Keep IAM role, web identity and environment credentials; SSO is disabled.
        let sdk_config = aws_config::defaults(aws_config::BehaviorVersion::latest())
            .region(aws_sdk_kms::config::Region::new(config.region.clone()))
            .load()
            .await;
        Ok(Self {
            client: aws_sdk_kms::Client::new(&sdk_config),
            key_id: config.key_id.clone(),
        })
    }

    async fn decrypt(&self, input: &str) -> Result<String, AwsKmsError> {
        use base64::Engine;
        let ciphertext = base64::engine::general_purpose::STANDARD
            .decode(input)
            .map_err(AwsKmsError::InvalidBase64)?;
        let output = self
            .client
            .decrypt()
            .set_key_id(self.key_id.clone())
            .ciphertext_blob(aws_sdk_kms::primitives::Blob::new(ciphertext))
            .send()
            .await
            .map_err(|error| AwsKmsError::Decrypt(Box::new(error)))?;
        let plaintext = output.plaintext.ok_or(AwsKmsError::MissingPlaintext)?;
        String::from_utf8(plaintext.into_inner()).map_err(AwsKmsError::InvalidUtf8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hyperswitch_masking::PeekInterface;

    #[tokio::test]
    async fn default_backend_preserves_plaintext() {
        let config = SecretsManagementConfig::default();
        let client = config.get_secret_management_client().await.unwrap();
        let secret = client
            .get_secret(Secret::new("plain-token".to_owned()))
            .await
            .unwrap();
        assert_eq!(secret.peek(), "plain-token");
        let another = client
            .get_secret(Secret::new("another-secret".to_owned()))
            .await
            .unwrap();
        assert_eq!(another.peek(), "another-secret");
    }

    #[test]
    fn hyperswitch_config_format() {
        let config: SecretsManagementConfig =
            serde_json::from_str(r#"{"secrets_manager":"no_encryption"}"#).unwrap();
        assert!(matches!(config, SecretsManagementConfig::NoEncryption));
    }

    #[cfg(feature = "aws_kms")]
    #[tokio::test]
    async fn invalid_region_fails_before_aws_access() {
        let config: SecretsManagementConfig =
            serde_json::from_str(r#"{"secrets_manager":"aws_kms","aws_kms":{"region":" "}}"#)
                .unwrap();
        assert!(matches!(
            config.get_secret_management_client().await,
            Err(SecretsManagementError::InvalidConfiguration(_))
        ));
    }
}
