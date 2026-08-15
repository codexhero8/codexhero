use crate::{
    CodexInstallation, CodexReadEvidence, DeepSeekModel, OperationRecord, RedactedError, SecretKey,
};
use async_trait::async_trait;
use std::path::Path;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialReplacementStatus {
    Prepared,
    Committed,
    Missing,
    Unknown,
}

#[async_trait]
pub trait SecureCredentialStore: Send + Sync {
    async fn put(&self, key: &SecretKey) -> Result<(), RedactedError>;
    async fn verify_helper_access(&self, expected: &SecretKey) -> Result<(), RedactedError>;
    async fn exists(&self) -> Result<bool, RedactedError>;
    async fn read_for_helper(&self) -> Result<SecretKey, RedactedError>;
    async fn delete(&self) -> Result<(), RedactedError>;
    async fn prepare_replacement(&self, operation_id: Uuid) -> Result<bool, RedactedError>;
    async fn rollback_replacement(&self, operation_id: Uuid) -> Result<(), RedactedError>;
    async fn commit_replacement(&self, operation_id: Uuid) -> Result<(), RedactedError>;
    async fn finalize_replacement(&self, _operation_id: Uuid) -> Result<(), RedactedError> {
        Ok(())
    }
    async fn replacement_status(
        &self,
        _operation_id: Uuid,
    ) -> Result<CredentialReplacementStatus, RedactedError> {
        Ok(CredentialReplacementStatus::Unknown)
    }
}

#[async_trait]
pub trait CodexEnvironment: Send + Sync {
    async fn detect(&self) -> Result<CodexInstallation, RedactedError>;
    async fn verify_loaded(&self, executable: &Path) -> Result<CodexReadEvidence, RedactedError>;
    async fn launch(&self, executable: &Path) -> Result<(), RedactedError>;
}

#[async_trait]
pub trait DeepSeekValidator: Send + Sync {
    async fn validate(&self, key: &SecretKey) -> Result<(), RedactedError>;

    async fn validate_model(
        &self,
        key: &SecretKey,
        _model: DeepSeekModel,
    ) -> Result<(), RedactedError> {
        self.validate(key).await
    }
}

#[async_trait]
pub trait OperationJournalStore: Send + Sync {
    async fn current(&self) -> Result<Option<OperationRecord>, RedactedError>;
    async fn save(&self, record: &OperationRecord) -> Result<(), RedactedError>;
    async fn load(&self, operation_id: Uuid) -> Result<OperationRecord, RedactedError>;
}
