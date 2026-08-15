use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt, path::PathBuf};
use uuid::Uuid;
use zeroize::{Zeroize, ZeroizeOnDrop};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeepSeekModel {
    #[serde(rename = "deepseek-v4-flash")]
    Flash,
    #[serde(rename = "deepseek-v4-pro")]
    Pro,
}

impl DeepSeekModel {
    pub const DEFAULT: Self = Self::Flash;

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Flash => "deepseek-v4-flash",
            Self::Pro => "deepseek-v4-pro",
        }
    }

    pub fn from_config(value: &str) -> Option<Self> {
        match value.trim_matches(['\'', '"']) {
            "deepseek-v4-flash" => Some(Self::Flash),
            "deepseek-v4-pro" => Some(Self::Pro),
            _ => None,
        }
    }
}

impl Default for DeepSeekModel {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectAction {
    Connect,
    ReplaceKey,
    SwitchModel,
}

#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct SecretKey(Vec<u8>);

impl SecretKey {
    pub fn new(value: impl Into<Vec<u8>>) -> Result<Self, RedactedError> {
        let value = value.into();
        if value.is_empty() {
            return Err(RedactedError::unchanged(ErrorCode::InvalidApiKey));
        }
        Ok(Self(value))
    }

    pub fn expose(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretKey([REDACTED])")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationPhase {
    DetectEnvironment,
    ProtectConfiguration,
    ValidateApiKey,
    ApplyAndVerify,
    OpenCodex,
    ProtectCurrentConfiguration,
    RestoreOriginalConfiguration,
    VerifyRestore,
    RemoveDeepSeekCredential,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OperationTerminalState {
    Committed,
    RolledBack,
    NeedsAttention,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationKind {
    #[default]
    Connect,
    Restore,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigWriteState {
    /// Old journal records did not persist enough information for a CAS rollback.
    #[default]
    Unknown,
    NotStarted,
    Applying,
    Applied,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialOperationState {
    #[default]
    Unknown,
    NotStarted,
    Preparing,
    Prepared,
    ActiveWritten,
    CleanupPending,
    Clean,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceWriteState {
    #[default]
    Unknown,
    NotStarted,
    Intent,
    Applied,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigImpact {
    Unchanged,
    RolledBack,
    NeedsAttention,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    InvalidApiKey,
    QuotaExceeded,
    NetworkUnreachable,
    RateLimited,
    DeepSeekUnavailable,
    ModelUnavailable,
    CodexNotInstalled,
    CodexVersionTooOld,
    ConfigSyntax,
    PermissionDenied,
    ExternalConflict,
    SnapshotCorrupt,
    RollbackFailed,
    CodexLaunchFailed,
    SecureStoreUnavailable,
    OperationInProgress,
    NeedsAttention,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{code:?}: {message} (diagnostic {diagnostic_id})")]
pub struct RedactedError {
    pub code: ErrorCode,
    pub message: String,
    pub config_impact: ConfigImpact,
    pub recommended_action: String,
    pub diagnostic_id: Uuid,
}

impl RedactedError {
    pub fn new(
        code: ErrorCode,
        impact: ConfigImpact,
        message: impl Into<String>,
        action: impl Into<String>,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            config_impact: impact,
            recommended_action: action.into(),
            diagnostic_id: Uuid::new_v4(),
        }
    }

    pub fn unchanged(code: ErrorCode) -> Self {
        let (message, action) = match code {
            ErrorCode::InvalidApiKey => ("DeepSeek API Key 无效。", "请替换 API Key 后重试。"),
            ErrorCode::CodexNotInstalled => ("未检测到 Codex。", "请安装并至少启动一次 Codex。"),
            ErrorCode::CodexVersionTooOld => {
                ("Codex 版本过低。", "请升级 Codex 到 0.144.0 或更高版本。")
            }
            ErrorCode::OperationInProgress => ("已有配置操作正在进行。", "请等待当前操作完成。"),
            _ => ("操作未完成，配置没有变化。", "请根据诊断信息重试。"),
        };
        Self::new(code, ConfigImpact::Unchanged, message, action)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexInstallation {
    pub executable: PathBuf,
    pub version: semver::Version,
    pub running: bool,
    pub codex_home: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedConfigValues {
    pub fields: BTreeMap<String, Option<String>>,
}

impl ManagedConfigValues {
    pub fn empty() -> Self {
        Self {
            fields: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedConfigSnapshot {
    pub config_existed: bool,
    pub models_existed: bool,
    pub before: ManagedConfigValues,
    pub config_bytes: Option<Vec<u8>>,
    pub models_bytes: Option<Vec<u8>>,
    pub config_sha256: Option<String>,
    pub models_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreField {
    pub field: String,
    pub before: Option<String>,
    pub written: Option<String>,
    pub current: Option<String>,
    pub conflict: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestoreMode {
    Direct,
    ConfirmExternalChange,
    Blocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestoreChangeCategory {
    Model,
    Authentication,
    Provider,
    ModelCatalog,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestorePreview {
    pub fields: Vec<RestoreField>,
    pub snapshot_valid: bool,
    pub mode: RestoreMode,
    pub requires_confirmation: bool,
    pub configuration_protected: bool,
    pub change_categories: Vec<RestoreChangeCategory>,
    pub exact_snapshot_available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationRecord {
    pub operation_id: Uuid,
    #[serde(default)]
    pub operation_kind: OperationKind,
    pub updated_at_epoch_ms: u64,
    pub phase: OperationPhase,
    pub terminal: Option<OperationTerminalState>,
    pub snapshot_sha256: Option<String>,
    #[serde(default)]
    pub rollback_snapshot_sha256: Option<String>,
    #[serde(default)]
    pub previous_committed_operation_id: Option<Uuid>,
    #[serde(default)]
    pub credential_existed_before: Option<bool>,
    #[serde(default)]
    pub credential_backup_pending: bool,
    #[serde(default)]
    pub credential_operation_state: CredentialOperationState,
    #[serde(default)]
    pub config_write_state: ConfigWriteState,
    #[serde(default)]
    pub config_resource_state: ResourceWriteState,
    #[serde(default)]
    pub models_resource_state: ResourceWriteState,
    #[serde(default)]
    pub config_before_sha256: Option<String>,
    #[serde(default)]
    pub models_before_sha256: Option<String>,
    #[serde(default)]
    pub config_after_sha256: Option<String>,
    #[serde(default)]
    pub models_after_sha256: Option<String>,
    #[serde(default)]
    pub restore_source_operation_id: Option<Uuid>,
    #[serde(default)]
    pub restore_mode: Option<RestoreMode>,
    #[serde(default)]
    pub restore_external_change_confirmed: bool,
    #[serde(default)]
    pub restore_selected_fields: Vec<String>,
    #[serde(default)]
    pub restore_key_delete_requested: bool,
    #[serde(default)]
    pub restore_key_deleted: bool,
    pub written: Option<ManagedConfigValues>,
    pub diagnostic_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectOutcome {
    pub operation_id: Uuid,
    pub terminal: OperationTerminalState,
    pub written: ManagedConfigValues,
    pub credential_helper_verified: bool,
    pub codex_evidence: CodexReadEvidence,
    pub codex_spawned: bool,
    pub restart_required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexReadEvidence {
    pub method: String,
    pub provider: String,
    pub model: String,
    pub catalog_loaded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreOutcome {
    pub preview: RestorePreview,
    pub configuration_verified: bool,
    pub key_deleted: bool,
    pub external_changes_overwritten: bool,
}
