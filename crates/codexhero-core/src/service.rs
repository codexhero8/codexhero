use crate::{
    ConfigImpact, ConfigTransaction, ConfigWriteState, ConnectAction, ConnectOutcome,
    CredentialOperationState, DeepSeekModel, ErrorCode, FileOperationJournal,
    ManagedConfigSnapshot, ManagedConfigValues, OperationKind, OperationPhase, OperationRecord,
    OperationTerminalState, RedactedError, ResourceWriteState, RestoreMode, RestoreOutcome,
    RestorePreview, SecretKey,
    ports::{
        CodexEnvironment, CredentialReplacementStatus, DeepSeekValidator, OperationJournalStore,
        SecureCredentialStore,
    },
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, path::Path, sync::Arc};
use tokio::sync::Mutex;
use uuid::Uuid;

pub type ProgressCallback = Arc<dyn Fn(Uuid, OperationPhase, &'static str) + Send + Sync>;

struct FailureCompensation<'a> {
    snapshot: &'a ManagedConfigSnapshot,
    credential_operation_started: bool,
    previous_committed: Option<&'a OperationRecord>,
}

pub struct ConnectDeepSeek<E, V, C> {
    environment: E,
    validator: V,
    credentials: C,
    config: ConfigTransaction,
    journal: FileOperationJournal,
    write_lock: Arc<Mutex<()>>,
}

impl<E, V, C> ConnectDeepSeek<E, V, C>
where
    E: CodexEnvironment,
    V: DeepSeekValidator,
    C: SecureCredentialStore,
{
    pub fn new(
        environment: E,
        validator: V,
        credentials: C,
        config: ConfigTransaction,
        journal: FileOperationJournal,
    ) -> Self {
        Self {
            environment,
            validator,
            credentials,
            config,
            journal,
            write_lock: Arc::new(Mutex::new(())),
        }
    }

    pub async fn execute(
        &self,
        key: SecretKey,
        helper_path: &Path,
        progress: ProgressCallback,
    ) -> Result<ConnectOutcome, RedactedError> {
        self.execute_action(
            ConnectAction::Connect,
            DeepSeekModel::DEFAULT,
            Some(key),
            helper_path,
            progress,
        )
        .await
    }

    pub async fn execute_action(
        &self,
        action: ConnectAction,
        requested_model: DeepSeekModel,
        key: Option<SecretKey>,
        helper_path: &Path,
        progress: ProgressCallback,
    ) -> Result<ConnectOutcome, RedactedError> {
        let _guard = self
            .write_lock
            .try_lock()
            .map_err(|_| RedactedError::unchanged(ErrorCode::OperationInProgress))?;
        let mut previous_record = self.journal.current().await?;
        if let Some(record) = &mut previous_record {
            match record.terminal {
                None => return Err(RedactedError::unchanged(ErrorCode::OperationInProgress)),
                Some(OperationTerminalState::NeedsAttention) => {
                    return Err(RedactedError::new(
                        ErrorCode::NeedsAttention,
                        ConfigImpact::NeedsAttention,
                        "存在需要人工处理的配置操作。",
                        "请先完成安全恢复。",
                    ));
                }
                Some(OperationTerminalState::Committed) => {
                    if record.credential_backup_pending {
                        self.credentials
                            .commit_replacement(record.operation_id)
                            .await
                            .map_err(|_| pending_credential_cleanup_error())?;
                        record.credential_backup_pending = false;
                        save_now(&self.journal, record).await?;
                        self.credentials
                            .finalize_replacement(record.operation_id)
                            .await?;
                    }
                }
                Some(OperationTerminalState::RolledBack) => {}
            }
        }
        if previous_record.as_ref().is_some_and(|record| {
            record.operation_kind == OperationKind::Restore
                && record.terminal == Some(OperationTerminalState::Committed)
        }) {
            let source_id = previous_record
                .as_ref()
                .and_then(|record| record.restore_source_operation_id)
                .ok_or_else(|| RedactedError::unchanged(ErrorCode::SnapshotCorrupt))?;
            let source = self.journal.load(source_id).await?;
            if source.operation_kind != OperationKind::Connect
                || source.terminal != Some(OperationTerminalState::Committed)
            {
                return Err(RedactedError::new(
                    ErrorCode::SnapshotCorrupt,
                    ConfigImpact::NeedsAttention,
                    "恢复操作引用的接入基线无法验证。",
                    "请停止自动操作并导出脱敏诊断。",
                ));
            }
            previous_record = Some(source);
        }
        let previous_committed = previous_record
            .filter(|record| record.terminal == Some(OperationTerminalState::Committed));
        let operation_id = Uuid::new_v4();
        let mut record = OperationRecord {
            operation_id,
            operation_kind: OperationKind::Connect,
            updated_at_epoch_ms: now_epoch_ms(),
            phase: OperationPhase::DetectEnvironment,
            terminal: None,
            snapshot_sha256: None,
            rollback_snapshot_sha256: None,
            previous_committed_operation_id: previous_committed
                .as_ref()
                .map(|previous| previous.operation_id),
            credential_existed_before: None,
            credential_backup_pending: false,
            credential_operation_state: CredentialOperationState::NotStarted,
            config_write_state: ConfigWriteState::NotStarted,
            config_resource_state: ResourceWriteState::NotStarted,
            models_resource_state: ResourceWriteState::NotStarted,
            config_before_sha256: None,
            models_before_sha256: None,
            config_after_sha256: None,
            models_after_sha256: None,
            restore_source_operation_id: None,
            restore_mode: None,
            restore_external_change_confirmed: false,
            restore_selected_fields: Vec::new(),
            restore_key_delete_requested: false,
            restore_key_deleted: false,
            written: None,
            diagnostic_id: None,
        };
        save_now(&self.journal, &mut record).await?;
        progress(operation_id, record.phase, "started");
        let installation = match self.environment.detect().await {
            Ok(installation) => installation,
            Err(error) => return self.finish_unchanged(record, error, &progress).await,
        };
        progress(operation_id, record.phase, "completed");

        record.phase = OperationPhase::ProtectConfiguration;
        save_now(&self.journal, &mut record).await?;
        progress(operation_id, record.phase, "started");
        let rollback_snapshot = match self.config.capture() {
            Ok(snapshot) => snapshot,
            Err(error) => return self.finish_unchanged(record, error, &progress).await,
        };
        let snapshot = match &previous_committed {
            Some(previous) => match self.journal.load_snapshot(previous.operation_id).await {
                Ok(snapshot) => snapshot,
                Err(error) => return self.finish_unchanged(record, error, &progress).await,
            },
            None => rollback_snapshot.clone(),
        };
        if let Err(error) = self.journal.save_snapshot(operation_id, &snapshot).await {
            return self.finish_unchanged(record, error, &progress).await;
        }
        if let Err(error) = self
            .journal
            .save_rollback_snapshot(operation_id, &rollback_snapshot)
            .await
        {
            return self.finish_unchanged(record, error, &progress).await;
        }
        record.snapshot_sha256 = match snapshot_digest(&snapshot) {
            Ok(digest) => Some(digest),
            Err(error) => return self.finish_unchanged(record, error, &progress).await,
        };
        record.rollback_snapshot_sha256 = match snapshot_digest(&rollback_snapshot) {
            Ok(digest) => Some(digest),
            Err(error) => return self.finish_unchanged(record, error, &progress).await,
        };
        record.config_before_sha256 = rollback_snapshot.config_sha256.clone();
        record.models_before_sha256 = rollback_snapshot.models_sha256.clone();
        save_now(&self.journal, &mut record).await?;
        progress(operation_id, record.phase, "completed");

        let effective_model = match action {
            ConnectAction::ReplaceKey => match self.config.current_deepseek_model() {
                Ok(Some(model)) => model,
                Ok(None) => {
                    return self
                        .finish_unchanged(
                            record,
                            RedactedError::unchanged(ErrorCode::ConfigSyntax),
                            &progress,
                        )
                        .await;
                }
                Err(error) => return self.finish_unchanged(record, error, &progress).await,
            },
            ConnectAction::Connect | ConnectAction::SwitchModel => requested_model,
        };
        let credential_operation_started = action != ConnectAction::SwitchModel;
        let validation_key = if credential_operation_started {
            match key {
                Some(key) => key,
                None => {
                    return self
                        .finish_unchanged(
                            record,
                            RedactedError::unchanged(ErrorCode::InvalidApiKey),
                            &progress,
                        )
                        .await;
                }
            }
        } else {
            match self.credentials.read_for_helper().await {
                Ok(key) => key,
                Err(error) => return self.finish_unchanged(record, error, &progress).await,
            }
        };

        record.phase = OperationPhase::ValidateApiKey;
        save_now(&self.journal, &mut record).await?;
        progress(operation_id, record.phase, "started");
        if let Err(error) = self
            .validator
            .validate_model(&validation_key, effective_model)
            .await
        {
            return self.finish_unchanged(record, error, &progress).await;
        }
        progress(operation_id, record.phase, "completed");

        record.phase = OperationPhase::ApplyAndVerify;
        save_now(&self.journal, &mut record).await?;
        progress(operation_id, record.phase, "started");
        if credential_operation_started {
            record.credential_operation_state = CredentialOperationState::Preparing;
            record.credential_backup_pending = true;
            save_now(&self.journal, &mut record).await?;
            let credential_existed_before =
                match self.credentials.prepare_replacement(operation_id).await {
                    Ok(existed) => existed,
                    Err(error) => {
                        return self
                            .finish_failed(
                                record,
                                error,
                                FailureCompensation {
                                    snapshot: &rollback_snapshot,
                                    credential_operation_started,
                                    previous_committed: previous_committed.as_ref(),
                                },
                                &progress,
                            )
                            .await;
                    }
                };
            record.credential_existed_before = Some(credential_existed_before);
            record.credential_operation_state = CredentialOperationState::Prepared;
            save_now(&self.journal, &mut record).await?;
            if let Err(error) = self.credentials.put(&validation_key).await {
                return self
                    .finish_failed(
                        record,
                        error,
                        FailureCompensation {
                            snapshot: &rollback_snapshot,
                            credential_operation_started,
                            previous_committed: previous_committed.as_ref(),
                        },
                        &progress,
                    )
                    .await;
            }
            if let Err(error) = self.credentials.verify_helper_access(&validation_key).await {
                return self
                    .finish_failed(
                        record,
                        error,
                        FailureCompensation {
                            snapshot: &rollback_snapshot,
                            credential_operation_started,
                            previous_committed: previous_committed.as_ref(),
                        },
                        &progress,
                    )
                    .await;
            }
            record.credential_operation_state = CredentialOperationState::ActiveWritten;
            save_now(&self.journal, &mut record).await?;
        }
        if let Err(error) = self
            .config
            .verify_plan_baseline(&record.config_before_sha256, &record.models_before_sha256)
        {
            return self
                .finish_failed(
                    record,
                    error,
                    FailureCompensation {
                        snapshot: &rollback_snapshot,
                        credential_operation_started,
                        previous_committed: previous_committed.as_ref(),
                    },
                    &progress,
                )
                .await;
        }
        let plan = match self
            .config
            .plan_apply_for_model(helper_path, effective_model)
        {
            Ok(plan) => plan,
            Err(error) => {
                return self
                    .finish_failed(
                        record,
                        error,
                        FailureCompensation {
                            snapshot: &rollback_snapshot,
                            credential_operation_started,
                            previous_committed: previous_committed.as_ref(),
                        },
                        &progress,
                    )
                    .await;
            }
        };
        record.config_after_sha256 = Some(plan.config_sha256.clone());
        record.models_after_sha256 = Some(plan.models_sha256.clone());
        record.config_write_state = ConfigWriteState::Applying;
        record.models_resource_state = ResourceWriteState::Intent;
        save_now(&self.journal, &mut record).await?;
        if let Err(error) = self
            .config
            .verify_plan_baseline(&record.config_before_sha256, &record.models_before_sha256)
        {
            return self
                .finish_failed(
                    record,
                    error,
                    FailureCompensation {
                        snapshot: &rollback_snapshot,
                        credential_operation_started,
                        previous_committed: previous_committed.as_ref(),
                    },
                    &progress,
                )
                .await;
        }
        if let Err(error) = self.config.apply_models(&plan) {
            return self
                .finish_failed(
                    record,
                    error,
                    FailureCompensation {
                        snapshot: &rollback_snapshot,
                        credential_operation_started,
                        previous_committed: previous_committed.as_ref(),
                    },
                    &progress,
                )
                .await;
        }
        record.models_resource_state = ResourceWriteState::Applied;
        save_now(&self.journal, &mut record).await?;
        record.config_resource_state = ResourceWriteState::Intent;
        save_now(&self.journal, &mut record).await?;
        let after_models = current_hashes(&self.config)?;
        if after_models.0 != record.config_before_sha256
            || after_models.1 != record.models_after_sha256
        {
            return self
                .finish_failed(
                    record,
                    external_config_conflict(),
                    FailureCompensation {
                        snapshot: &rollback_snapshot,
                        credential_operation_started,
                        previous_committed: previous_committed.as_ref(),
                    },
                    &progress,
                )
                .await;
        }
        if let Err(error) = self.config.apply_config(&plan) {
            return self
                .finish_failed(
                    record,
                    error,
                    FailureCompensation {
                        snapshot: &rollback_snapshot,
                        credential_operation_started,
                        previous_committed: previous_committed.as_ref(),
                    },
                    &progress,
                )
                .await;
        }
        record.config_resource_state = ResourceWriteState::Applied;
        save_now(&self.journal, &mut record).await?;
        let written = match self.config.verify_for_model(helper_path, effective_model) {
            Ok(values) => values,
            Err(error) => {
                return self
                    .finish_failed(
                        record,
                        error,
                        FailureCompensation {
                            snapshot: &rollback_snapshot,
                            credential_operation_started,
                            previous_committed: previous_committed.as_ref(),
                        },
                        &progress,
                    )
                    .await;
            }
        };
        let applied_snapshot = match self.config.capture() {
            Ok(snapshot) => snapshot,
            Err(error) => {
                return self
                    .finish_failed(
                        record,
                        error,
                        FailureCompensation {
                            snapshot: &rollback_snapshot,
                            credential_operation_started,
                            previous_committed: previous_committed.as_ref(),
                        },
                        &progress,
                    )
                    .await;
            }
        };
        record.written = Some(written.clone());
        if applied_snapshot.config_sha256 != record.config_after_sha256
            || applied_snapshot.models_sha256 != record.models_after_sha256
        {
            return self
                .finish_failed(
                    record,
                    external_config_conflict(),
                    FailureCompensation {
                        snapshot: &rollback_snapshot,
                        credential_operation_started,
                        previous_committed: previous_committed.as_ref(),
                    },
                    &progress,
                )
                .await;
        }
        record.config_write_state = ConfigWriteState::Applied;
        save_now(&self.journal, &mut record).await?;
        progress(operation_id, record.phase, "completed");

        record.phase = OperationPhase::OpenCodex;
        save_now(&self.journal, &mut record).await?;
        progress(operation_id, record.phase, "started");
        let codex_evidence = match self
            .environment
            .verify_loaded(&installation.executable)
            .await
        {
            Ok(evidence) => evidence,
            Err(error) => {
                return self
                    .finish_failed(
                        record,
                        error,
                        FailureCompensation {
                            snapshot: &rollback_snapshot,
                            credential_operation_started,
                            previous_committed: previous_committed.as_ref(),
                        },
                        &progress,
                    )
                    .await;
            }
        };
        if !codex_evidence.catalog_loaded
            || !codex_evidence.provider.eq_ignore_ascii_case("deepseek")
            || DeepSeekModel::from_config(&codex_evidence.model) != Some(effective_model)
        {
            return self
                .finish_failed(
                    record,
                    RedactedError::unchanged(ErrorCode::ConfigSyntax),
                    FailureCompensation {
                        snapshot: &rollback_snapshot,
                        credential_operation_started,
                        previous_committed: previous_committed.as_ref(),
                    },
                    &progress,
                )
                .await;
        }
        if let Err(error) = self.environment.launch(&installation.executable).await {
            return self
                .finish_failed(
                    record,
                    error,
                    FailureCompensation {
                        snapshot: &rollback_snapshot,
                        credential_operation_started,
                        previous_committed: previous_committed.as_ref(),
                    },
                    &progress,
                )
                .await;
        }
        if credential_operation_started {
            record.credential_operation_state = CredentialOperationState::CleanupPending;
            save_now(&self.journal, &mut record).await?;
            if self
                .credentials
                .commit_replacement(operation_id)
                .await
                .is_err()
            {
                let error = pending_credential_cleanup_error();
                record.diagnostic_id = Some(error.diagnostic_id);
                save_now(&self.journal, &mut record).await?;
                return Err(error);
            }
            record.credential_backup_pending = false;
            record.credential_operation_state = CredentialOperationState::Clean;
        }
        record.terminal = Some(OperationTerminalState::Committed);
        save_now(&self.journal, &mut record).await?;
        if credential_operation_started {
            self.credentials.finalize_replacement(operation_id).await?;
        }
        progress(operation_id, record.phase, "completed");
        Ok(ConnectOutcome {
            operation_id,
            terminal: OperationTerminalState::Committed,
            written,
            credential_helper_verified: true,
            codex_evidence,
            codex_spawned: !installation.running,
            restart_required: installation.running,
        })
    }

    async fn finish_unchanged(
        &self,
        mut record: OperationRecord,
        original: RedactedError,
        progress: &ProgressCallback,
    ) -> Result<ConnectOutcome, RedactedError> {
        progress(record.operation_id, record.phase, "failed");
        record.terminal = Some(OperationTerminalState::RolledBack);
        record.diagnostic_id = Some(original.diagnostic_id);
        save_now(&self.journal, &mut record).await?;
        if let Some(previous_id) = record.previous_committed_operation_id {
            match self.journal.load(previous_id).await {
                Ok(previous) if previous.terminal == Some(OperationTerminalState::Committed) => {
                    self.journal.save(&previous).await?;
                }
                _ => {
                    let error = RedactedError::new(
                        ErrorCode::RollbackFailed,
                        ConfigImpact::NeedsAttention,
                        "上一次成功接入记录无法验证。",
                        "请停止自动操作并导出脱敏诊断。",
                    );
                    record.terminal = Some(OperationTerminalState::NeedsAttention);
                    record.diagnostic_id = Some(error.diagnostic_id);
                    save_now(&self.journal, &mut record).await?;
                    return Err(error);
                }
            }
        }
        Err(RedactedError {
            config_impact: ConfigImpact::RolledBack,
            ..original
        })
    }

    async fn finish_failed(
        &self,
        mut record: OperationRecord,
        original: RedactedError,
        compensation: FailureCompensation<'_>,
        progress: &ProgressCallback,
    ) -> Result<ConnectOutcome, RedactedError> {
        progress(record.operation_id, record.phase, "failed");
        let rollback = rollback_config_cas(&self.config, &record, compensation.snapshot);
        match rollback {
            Ok(()) => {
                let credential_cleanup = if compensation.credential_operation_started {
                    self.credentials
                        .rollback_replacement(record.operation_id)
                        .await
                } else {
                    Ok(())
                };
                if credential_cleanup.is_err() {
                    return self.mark_needs_attention(record).await;
                }
                record.terminal = Some(OperationTerminalState::RolledBack);
                record.credential_backup_pending = false;
                record.credential_operation_state = CredentialOperationState::Clean;
                record.diagnostic_id = Some(original.diagnostic_id);
                save_now(&self.journal, &mut record).await?;
                if let Some(previous) = compensation.previous_committed {
                    self.journal.save(previous).await?;
                }
                Err(RedactedError {
                    config_impact: ConfigImpact::RolledBack,
                    ..original
                })
            }
            Err(_) => self.mark_needs_attention(record).await,
        }
    }

    async fn mark_needs_attention(
        &self,
        mut record: OperationRecord,
    ) -> Result<ConnectOutcome, RedactedError> {
        let error = RedactedError::new(
            ErrorCode::RollbackFailed,
            ConfigImpact::NeedsAttention,
            "配置补偿无法完整验证。",
            "请停止自动操作并导出脱敏诊断。",
        );
        record.terminal = Some(OperationTerminalState::NeedsAttention);
        record.diagnostic_id = Some(error.diagnostic_id);
        save_now(&self.journal, &mut record).await?;
        Err(error)
    }
}

fn snapshot_digest(snapshot: &ManagedConfigSnapshot) -> Result<String, RedactedError> {
    let bytes = serde_json::to_vec(snapshot)
        .map_err(|_| RedactedError::unchanged(ErrorCode::SnapshotCorrupt))?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

fn external_config_conflict() -> RedactedError {
    RedactedError::new(
        ErrorCode::ExternalConflict,
        ConfigImpact::NeedsAttention,
        "配置在事务期间被其他程序修改，已停止自动回滚。",
        "请检查冲突并使用脱敏诊断进行人工恢复。",
    )
}

fn current_hashes(
    config: &ConfigTransaction,
) -> Result<(Option<String>, Option<String>), RedactedError> {
    let snapshot = config.capture().map_err(|_| external_config_conflict())?;
    Ok((snapshot.config_sha256, snapshot.models_sha256))
}

fn hashes_equal(
    actual: &(Option<String>, Option<String>),
    config_hash: &Option<String>,
    models_hash: &Option<String>,
) -> bool {
    actual.0 == *config_hash && actual.1 == *models_hash
}

fn rollback_config_cas(
    config: &ConfigTransaction,
    record: &OperationRecord,
    snapshot: &ManagedConfigSnapshot,
) -> Result<(), RedactedError> {
    if record.config_resource_state == ResourceWriteState::NotStarted
        && record.models_resource_state == ResourceWriteState::NotStarted
    {
        return Ok(());
    }
    let current = current_hashes(config)?;
    if !resource_hash_allowed(
        &current.0,
        record.config_resource_state,
        &record.config_before_sha256,
        &record.config_after_sha256,
    ) || !resource_hash_allowed(
        &current.1,
        record.models_resource_state,
        &record.models_before_sha256,
        &record.models_after_sha256,
    ) {
        return Err(external_config_conflict());
    }
    config.rollback(snapshot)
}

fn resource_hash_allowed(
    current: &Option<String>,
    state: ResourceWriteState,
    before: &Option<String>,
    after: &Option<String>,
) -> bool {
    match state {
        ResourceWriteState::NotStarted => current == before,
        ResourceWriteState::Intent => current == before || current == after,
        ResourceWriteState::Applied => current == after,
        ResourceWriteState::Unknown => false,
    }
}

fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

fn pending_credential_cleanup_error() -> RedactedError {
    RedactedError::new(
        ErrorCode::SecureStoreUnavailable,
        ConfigImpact::NeedsAttention,
        "系统安全存储中仍有待清理的凭据补偿记录。",
        "请解锁系统凭据存储后重试。",
    )
}

async fn save_now(
    journal: &impl OperationJournalStore,
    record: &mut OperationRecord,
) -> Result<(), RedactedError> {
    record.updated_at_epoch_ms = now_epoch_ms();
    journal.save(record).await
}

pub struct RecoverDeepSeek<C> {
    credentials: C,
    config: ConfigTransaction,
    journal: FileOperationJournal,
}

impl<C: SecureCredentialStore> RecoverDeepSeek<C> {
    pub fn new(credentials: C, config: ConfigTransaction, journal: FileOperationJournal) -> Self {
        Self {
            credentials,
            config,
            journal,
        }
    }

    pub async fn execute(&self) -> Result<Option<OperationTerminalState>, RedactedError> {
        let Some(mut record) = self.journal.current().await? else {
            return Ok(None);
        };
        if record.terminal == Some(OperationTerminalState::Committed) {
            if record.credential_backup_pending {
                match self
                    .credentials
                    .replacement_status(record.operation_id)
                    .await?
                {
                    CredentialReplacementStatus::Committed => {}
                    CredentialReplacementStatus::Prepared => self
                        .credentials
                        .commit_replacement(record.operation_id)
                        .await
                        .map_err(|_| pending_credential_cleanup_error())?,
                    CredentialReplacementStatus::Missing | CredentialReplacementStatus::Unknown => {
                        return Err(pending_credential_cleanup_error());
                    }
                }
                record.credential_backup_pending = false;
                save_now(&self.journal, &mut record).await?;
                self.credentials
                    .finalize_replacement(record.operation_id)
                    .await?;
            }
            return Ok(record.terminal);
        }
        if record.terminal.is_some() {
            return Ok(record.terminal);
        }

        if record.operation_kind == OperationKind::Restore {
            return self.recover_restore(record).await;
        }

        if record.credential_operation_state == CredentialOperationState::CleanupPending
            && record.config_write_state == ConfigWriteState::Applied
        {
            self.credentials
                .commit_replacement(record.operation_id)
                .await
                .map_err(|_| pending_credential_cleanup_error())?;
            record.credential_backup_pending = false;
            record.credential_operation_state = CredentialOperationState::Clean;
            record.terminal = Some(OperationTerminalState::Committed);
            save_now(&self.journal, &mut record).await?;
            self.credentials
                .finalize_replacement(record.operation_id)
                .await?;
            return Ok(record.terminal);
        }

        let compensation = match record.phase {
            OperationPhase::DetectEnvironment
            | OperationPhase::ProtectConfiguration
            | OperationPhase::ValidateApiKey
            | OperationPhase::ProtectCurrentConfiguration => Ok(()),
            OperationPhase::ApplyAndVerify
            | OperationPhase::OpenCodex
            | OperationPhase::RestoreOriginalConfiguration
            | OperationPhase::VerifyRestore
            | OperationPhase::RemoveDeepSeekCredential => self.rollback_incomplete(&record).await,
        };

        match compensation {
            Ok(()) => {
                record.terminal = Some(OperationTerminalState::RolledBack);
                record.credential_backup_pending = false;
                save_now(&self.journal, &mut record).await?;
                if let Some(previous_id) = record.previous_committed_operation_id {
                    let previous = self.journal.load(previous_id).await?;
                    if previous.terminal != Some(OperationTerminalState::Committed) {
                        return self.needs_attention(record).await;
                    }
                    self.journal.save(&previous).await?;
                }
                Ok(Some(OperationTerminalState::RolledBack))
            }
            Err(_) => self.needs_attention(record).await,
        }
    }

    async fn rollback_incomplete(&self, record: &OperationRecord) -> Result<(), RedactedError> {
        let snapshot = self
            .journal
            .load_rollback_snapshot(record.operation_id)
            .await?;
        if snapshot_digest(&snapshot)?
            != record.rollback_snapshot_sha256.clone().unwrap_or_default()
        {
            return Err(RedactedError::new(
                ErrorCode::SnapshotCorrupt,
                ConfigImpact::NeedsAttention,
                "事务回滚快照校验失败。",
                "请停止自动操作并导出脱敏诊断。",
            ));
        }
        rollback_config_cas(&self.config, record, &snapshot)?;
        if record.credential_backup_pending {
            self.credentials
                .rollback_replacement(record.operation_id)
                .await?;
        }
        Ok(())
    }

    async fn recover_restore(
        &self,
        mut record: OperationRecord,
    ) -> Result<Option<OperationTerminalState>, RedactedError> {
        match record.config_write_state {
            ConfigWriteState::NotStarted => {
                record.terminal = Some(OperationTerminalState::RolledBack);
                save_now(&self.journal, &mut record).await?;
                self.restore_source_as_current(&record).await?;
                Ok(record.terminal)
            }
            ConfigWriteState::Applying => {
                let snapshot = self
                    .journal
                    .load_rollback_snapshot(record.operation_id)
                    .await?;
                if snapshot_digest(&snapshot)?
                    != record.rollback_snapshot_sha256.clone().unwrap_or_default()
                    || rollback_config_cas(&self.config, &record, &snapshot).is_err()
                {
                    return self.needs_attention(record).await;
                }
                record.terminal = Some(OperationTerminalState::RolledBack);
                save_now(&self.journal, &mut record).await?;
                self.restore_source_as_current(&record).await?;
                Ok(record.terminal)
            }
            ConfigWriteState::Unknown => self.needs_attention(record).await,
            ConfigWriteState::Applied => {
                let current = current_hashes(&self.config)?;
                if !hashes_equal(
                    &current,
                    &record.config_after_sha256,
                    &record.models_after_sha256,
                ) {
                    if record.credential_backup_pending
                        || matches!(
                            record.credential_operation_state,
                            CredentialOperationState::Prepared
                                | CredentialOperationState::CleanupPending
                        )
                    {
                        if self
                            .credentials
                            .rollback_replacement(record.operation_id)
                            .await
                            .is_err()
                        {
                            return self.needs_attention(record).await;
                        }
                        record.restore_key_deleted = false;
                        record.credential_backup_pending = false;
                        record.credential_operation_state = CredentialOperationState::Clean;
                        save_now(&self.journal, &mut record).await?;
                    }
                    return self.needs_attention(record).await;
                }
                if record.restore_key_delete_requested && !record.restore_key_deleted {
                    record.credential_backup_pending = true;
                    record.credential_operation_state = CredentialOperationState::Preparing;
                    save_now(&self.journal, &mut record).await?;
                    self.credentials
                        .prepare_replacement(record.operation_id)
                        .await?;
                    ensure_final_restore_cas(&self.config, &record)?;
                    self.credentials.delete().await?;
                    record.restore_key_deleted = true;
                    record.credential_operation_state = CredentialOperationState::CleanupPending;
                    save_now(&self.journal, &mut record).await?;
                }
                if record.restore_key_delete_requested && record.credential_backup_pending {
                    if ensure_final_restore_cas(&self.config, &record).is_err() {
                        self.credentials
                            .rollback_replacement(record.operation_id)
                            .await?;
                        return self.needs_attention(record).await;
                    }
                    self.credentials
                        .commit_replacement(record.operation_id)
                        .await?;
                    record.credential_backup_pending = false;
                    record.credential_operation_state = CredentialOperationState::Clean;
                    save_now(&self.journal, &mut record).await?;
                    self.credentials
                        .finalize_replacement(record.operation_id)
                        .await?;
                }
                record.terminal = Some(if record.restore_key_delete_requested {
                    OperationTerminalState::RolledBack
                } else {
                    OperationTerminalState::Committed
                });
                save_now(&self.journal, &mut record).await?;
                Ok(record.terminal)
            }
        }
    }

    async fn restore_source_as_current(
        &self,
        restore_record: &OperationRecord,
    ) -> Result<(), RedactedError> {
        let source_id = restore_record.restore_source_operation_id.ok_or_else(|| {
            RedactedError::new(
                ErrorCode::SnapshotCorrupt,
                ConfigImpact::NeedsAttention,
                "恢复操作缺少原始接入记录。",
                "请停止自动操作并导出诊断。",
            )
        })?;
        let source = self.journal.load(source_id).await?;
        if source.operation_kind != OperationKind::Connect
            || source.terminal != Some(OperationTerminalState::Committed)
        {
            return Err(RedactedError::new(
                ErrorCode::SnapshotCorrupt,
                ConfigImpact::NeedsAttention,
                "原始接入记录无法验证。",
                "请停止自动操作并导出诊断。",
            ));
        }
        self.journal.save(&source).await
    }

    async fn needs_attention(
        &self,
        mut record: OperationRecord,
    ) -> Result<Option<OperationTerminalState>, RedactedError> {
        let error = RedactedError::new(
            ErrorCode::RollbackFailed,
            ConfigImpact::NeedsAttention,
            "未完成操作无法安全收敛。",
            "请停止自动操作并导出脱敏诊断。",
        );
        record.terminal = Some(OperationTerminalState::NeedsAttention);
        record.diagnostic_id = Some(error.diagnostic_id);
        save_now(&self.journal, &mut record).await?;
        Err(error)
    }
}

pub struct RestoreDeepSeek<C> {
    credentials: C,
    config: ConfigTransaction,
    journal: FileOperationJournal,
    write_lock: Arc<Mutex<()>>,
}

impl<C: SecureCredentialStore> RestoreDeepSeek<C> {
    pub fn new(credentials: C, config: ConfigTransaction, journal: FileOperationJournal) -> Self {
        Self {
            credentials,
            config,
            journal,
            write_lock: Arc::new(Mutex::new(())),
        }
    }

    async fn baseline(
        &self,
    ) -> Result<(OperationRecord, ManagedConfigSnapshot, ManagedConfigValues), RedactedError> {
        let current = self.journal.current().await?.ok_or_else(|| {
            RedactedError::new(
                ErrorCode::SnapshotCorrupt,
                ConfigImpact::NeedsAttention,
                "未找到可验证的接入记录。",
                "请停止自动恢复并导出诊断。",
            )
        })?;
        if current.terminal != Some(OperationTerminalState::Committed) {
            return Err(RedactedError::new(
                ErrorCode::SnapshotCorrupt,
                ConfigImpact::NeedsAttention,
                "接入记录没有可恢复终态。",
                "请停止自动恢复并导出诊断。",
            ));
        }
        let mut record = if current.operation_kind == OperationKind::Restore {
            let source_id = current.restore_source_operation_id.ok_or_else(|| {
                RedactedError::new(
                    ErrorCode::SnapshotCorrupt,
                    ConfigImpact::NeedsAttention,
                    "恢复操作缺少原始接入记录。",
                    "请停止自动恢复并导出诊断。",
                )
            })?;
            self.journal.load(source_id).await?
        } else {
            current
        };
        if record.operation_kind != OperationKind::Connect
            || record.terminal != Some(OperationTerminalState::Committed)
        {
            return Err(RedactedError::new(
                ErrorCode::SnapshotCorrupt,
                ConfigImpact::NeedsAttention,
                "原始接入记录无法验证。",
                "请停止自动恢复并导出诊断。",
            ));
        }
        if record.credential_backup_pending {
            self.credentials
                .commit_replacement(record.operation_id)
                .await
                .map_err(|_| pending_credential_cleanup_error())?;
            record.credential_backup_pending = false;
            save_now(&self.journal, &mut record).await?;
            self.credentials
                .finalize_replacement(record.operation_id)
                .await?;
        }
        let snapshot = self.journal.load_snapshot(record.operation_id).await?;
        if snapshot_digest(&snapshot)? != record.snapshot_sha256.clone().unwrap_or_default() {
            return Err(RedactedError::new(
                ErrorCode::SnapshotCorrupt,
                ConfigImpact::NeedsAttention,
                "配置快照校验失败。",
                "请停止自动恢复并导出诊断。",
            ));
        }
        let written = record
            .written
            .clone()
            .ok_or_else(|| RedactedError::unchanged(ErrorCode::SnapshotCorrupt))?;
        Ok((record, snapshot, written))
    }

    pub async fn preview(&self) -> Result<RestorePreview, RedactedError> {
        let (record, snapshot, written) = self.baseline().await?;
        self.config.preview_restore(
            &snapshot,
            &written,
            record.config_after_sha256.as_deref(),
            record.models_after_sha256.as_deref(),
        )
    }

    pub async fn execute(
        &self,
        confirm_external_change: bool,
        progress: ProgressCallback,
    ) -> Result<RestoreOutcome, RedactedError> {
        let _guard = self
            .write_lock
            .try_lock()
            .map_err(|_| RedactedError::unchanged(ErrorCode::OperationInProgress))?;
        let (source_record, snapshot, written) = self.baseline().await?;
        let preview = self.config.preview_restore(
            &snapshot,
            &written,
            source_record.config_after_sha256.as_deref(),
            source_record.models_after_sha256.as_deref(),
        )?;
        if preview.mode == RestoreMode::Blocked {
            return Err(RedactedError::new(
                ErrorCode::SnapshotCorrupt,
                ConfigImpact::NeedsAttention,
                "无法验证接入前配置，已停止自动恢复。",
                "请停止自动操作并导出脱敏诊断。",
            ));
        }
        if preview.requires_confirmation && !confirm_external_change {
            return Err(RedactedError::new(
                ErrorCode::ExternalConflict,
                ConfigImpact::Unchanged,
                "检测到接入后修改，确认后才能安全恢复。",
                "请确认恢复 codexhero 管理的 DeepSeek 配置。",
            ));
        }
        let before = self.config.capture()?;
        let operation_id = Uuid::new_v4();
        progress(
            operation_id,
            OperationPhase::ProtectCurrentConfiguration,
            "started",
        );
        if let Err(error) = self
            .journal
            .save_rollback_snapshot(operation_id, &before)
            .await
        {
            progress(
                operation_id,
                OperationPhase::ProtectCurrentConfiguration,
                "failed",
            );
            return Err(error);
        }
        progress(
            operation_id,
            OperationPhase::ProtectCurrentConfiguration,
            "completed",
        );
        let selected = preview
            .fields
            .iter()
            .map(|field| field.field.clone())
            .collect::<BTreeSet<_>>();
        let mut record = OperationRecord {
            operation_id,
            operation_kind: OperationKind::Restore,
            updated_at_epoch_ms: now_epoch_ms(),
            phase: OperationPhase::ProtectCurrentConfiguration,
            terminal: None,
            snapshot_sha256: source_record.snapshot_sha256.clone(),
            rollback_snapshot_sha256: Some(snapshot_digest(&before)?),
            previous_committed_operation_id: Some(source_record.operation_id),
            credential_existed_before: None,
            credential_backup_pending: false,
            credential_operation_state: CredentialOperationState::NotStarted,
            config_write_state: ConfigWriteState::NotStarted,
            config_resource_state: ResourceWriteState::NotStarted,
            models_resource_state: ResourceWriteState::NotStarted,
            config_before_sha256: before.config_sha256.clone(),
            models_before_sha256: before.models_sha256.clone(),
            config_after_sha256: None,
            models_after_sha256: None,
            restore_source_operation_id: Some(source_record.operation_id),
            restore_mode: Some(preview.mode),
            restore_external_change_confirmed: confirm_external_change,
            restore_selected_fields: selected.iter().cloned().collect(),
            restore_key_delete_requested: false,
            restore_key_deleted: false,
            written: Some(written.clone()),
            diagnostic_id: None,
        };
        save_now(&self.journal, &mut record).await?;
        record.phase = OperationPhase::RestoreOriginalConfiguration;
        progress(
            operation_id,
            OperationPhase::RestoreOriginalConfiguration,
            "started",
        );
        let plan = self.config.plan_restore(
            &snapshot,
            &written,
            source_record.config_after_sha256.as_deref(),
            source_record.models_after_sha256.as_deref(),
        )?;
        record.config_after_sha256 = plan.config_sha256.clone();
        record.models_after_sha256 = plan.models_sha256.clone();
        record.config_write_state = ConfigWriteState::Applying;
        record.config_resource_state = ResourceWriteState::Intent;
        save_now(&self.journal, &mut record).await?;
        if let Err(error) = self.config.apply_restore_config(&plan) {
            progress(
                operation_id,
                OperationPhase::RestoreOriginalConfiguration,
                "failed",
            );
            return self
                .finish_restore_write_failure(record, source_record, error)
                .await;
        }
        record.config_resource_state = ResourceWriteState::Applied;
        save_now(&self.journal, &mut record).await?;
        if plan.models_sha256 != record.models_before_sha256 {
            record.models_resource_state = ResourceWriteState::Intent;
            save_now(&self.journal, &mut record).await?;
        }
        if let Err(error) = self.config.apply_restore_models(&plan) {
            progress(
                operation_id,
                OperationPhase::RestoreOriginalConfiguration,
                "failed",
            );
            return self
                .finish_restore_write_failure(record, source_record, error)
                .await;
        }
        record.models_resource_state = if plan.models_sha256 == record.models_before_sha256 {
            ResourceWriteState::NotStarted
        } else {
            ResourceWriteState::Applied
        };
        save_now(&self.journal, &mut record).await?;
        progress(
            operation_id,
            OperationPhase::RestoreOriginalConfiguration,
            "completed",
        );
        record.phase = OperationPhase::VerifyRestore;
        save_now(&self.journal, &mut record).await?;
        progress(operation_id, OperationPhase::VerifyRestore, "started");
        let verified_preview = match self.config.verify_restore_plan(
            &plan,
            &snapshot,
            &written,
            source_record.config_after_sha256.as_deref(),
            source_record.models_after_sha256.as_deref(),
        ) {
            Ok(preview) => preview,
            Err(error) => {
                progress(operation_id, OperationPhase::VerifyRestore, "failed");
                return self
                    .finish_restore_write_failure(record, source_record, error)
                    .await;
            }
        };
        progress(operation_id, OperationPhase::VerifyRestore, "completed");
        let after = self.config.capture()?;
        record.config_after_sha256 = after.config_sha256;
        record.models_after_sha256 = after.models_sha256;
        record.config_write_state = ConfigWriteState::Applied;
        record.restore_key_delete_requested = true;
        save_now(&self.journal, &mut record).await?;
        record.phase = OperationPhase::RemoveDeepSeekCredential;
        save_now(&self.journal, &mut record).await?;
        progress(
            operation_id,
            OperationPhase::RemoveDeepSeekCredential,
            "started",
        );
        if let Err(error) = self.complete_restore_key_deletion(&mut record).await {
            progress(
                operation_id,
                OperationPhase::RemoveDeepSeekCredential,
                "failed",
            );
            record.terminal = Some(OperationTerminalState::NeedsAttention);
            record.diagnostic_id = Some(error.diagnostic_id);
            save_now(&self.journal, &mut record).await?;
            return Err(error);
        }
        progress(
            operation_id,
            OperationPhase::RemoveDeepSeekCredential,
            "completed",
        );
        record.terminal = Some(OperationTerminalState::RolledBack);
        save_now(&self.journal, &mut record).await?;
        Ok(RestoreOutcome {
            preview: verified_preview,
            configuration_verified: true,
            key_deleted: true,
            external_changes_overwritten: preview.requires_confirmation,
        })
    }

    async fn finish_restore_write_failure(
        &self,
        mut record: OperationRecord,
        source_record: OperationRecord,
        error: RedactedError,
    ) -> Result<RestoreOutcome, RedactedError> {
        let snapshot = self
            .journal
            .load_rollback_snapshot(record.operation_id)
            .await?;
        if rollback_config_cas(&self.config, &record, &snapshot).is_ok() {
            record.terminal = Some(OperationTerminalState::RolledBack);
            save_now(&self.journal, &mut record).await?;
            self.journal.save(&source_record).await?;
            return Err(RedactedError {
                config_impact: ConfigImpact::RolledBack,
                ..error
            });
        }
        let conflict = external_config_conflict();
        record.terminal = Some(OperationTerminalState::NeedsAttention);
        record.diagnostic_id = Some(conflict.diagnostic_id);
        save_now(&self.journal, &mut record).await?;
        Err(conflict)
    }

    async fn complete_restore_key_deletion(
        &self,
        record: &mut OperationRecord,
    ) -> Result<(), RedactedError> {
        ensure_final_restore_cas(&self.config, record)?;
        record.credential_backup_pending = true;
        record.credential_operation_state = CredentialOperationState::Preparing;
        save_now(&self.journal, record).await?;
        self.credentials
            .prepare_replacement(record.operation_id)
            .await?;
        record.credential_operation_state = CredentialOperationState::Prepared;
        save_now(&self.journal, record).await?;
        if ensure_final_restore_cas(&self.config, record).is_err() {
            self.credentials
                .rollback_replacement(record.operation_id)
                .await?;
            record.credential_backup_pending = false;
            record.credential_operation_state = CredentialOperationState::Clean;
            return Err(external_config_conflict());
        }
        self.credentials.delete().await?;
        record.restore_key_deleted = true;
        record.credential_operation_state = CredentialOperationState::CleanupPending;
        save_now(&self.journal, record).await?;
        if ensure_final_restore_cas(&self.config, record).is_err() {
            self.credentials
                .rollback_replacement(record.operation_id)
                .await?;
            record.restore_key_deleted = false;
            record.credential_backup_pending = false;
            record.credential_operation_state = CredentialOperationState::Clean;
            return Err(external_config_conflict());
        }
        self.credentials
            .commit_replacement(record.operation_id)
            .await?;
        record.credential_backup_pending = false;
        record.credential_operation_state = CredentialOperationState::Clean;
        save_now(&self.journal, record).await?;
        self.credentials
            .finalize_replacement(record.operation_id)
            .await?;
        Ok(())
    }
}

fn ensure_final_restore_cas(
    config: &ConfigTransaction,
    record: &OperationRecord,
) -> Result<(), RedactedError> {
    let current = current_hashes(config)?;
    if hashes_equal(
        &current,
        &record.config_after_sha256,
        &record.models_after_sha256,
    ) {
        Ok(())
    } else {
        Err(external_config_conflict())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CodexInstallation, NativeConfigFilesystem, ports::*};
    use async_trait::async_trait;
    use semver::Version;
    use std::{
        path::PathBuf,
        sync::{
            Mutex as StdMutex,
            atomic::{AtomicBool, Ordering},
        },
    };

    struct Environment {
        executable: PathBuf,
        fail_detect: bool,
        fail_launch: bool,
    }
    #[async_trait]
    impl CodexEnvironment for Environment {
        async fn detect(&self) -> Result<CodexInstallation, RedactedError> {
            if self.fail_detect {
                return Err(RedactedError::unchanged(ErrorCode::CodexNotInstalled));
            }
            Ok(CodexInstallation {
                executable: self.executable.clone(),
                version: Version::new(0, 144, 0),
                running: false,
                codex_home: PathBuf::from("unused"),
            })
        }
        async fn verify_loaded(&self, _: &Path) -> Result<crate::CodexReadEvidence, RedactedError> {
            let config_path = self
                .executable
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .join("codex/config.toml");
            let config = std::fs::read_to_string(config_path).unwrap_or_default();
            let model = if config.contains(DeepSeekModel::Pro.as_str()) {
                DeepSeekModel::Pro
            } else {
                DeepSeekModel::Flash
            };
            Ok(crate::CodexReadEvidence {
                method: "mock debug models".into(),
                provider: "deepseek".into(),
                model: model.as_str().into(),
                catalog_loaded: true,
            })
        }
        async fn launch(&self, _: &Path) -> Result<(), RedactedError> {
            if self.fail_launch {
                Err(RedactedError::unchanged(ErrorCode::CodexLaunchFailed))
            } else {
                Ok(())
            }
        }
    }
    struct Validator;
    #[async_trait]
    impl DeepSeekValidator for Validator {
        async fn validate(&self, _: &SecretKey) -> Result<(), RedactedError> {
            Ok(())
        }
    }

    struct RejectProValidator;
    #[async_trait]
    impl DeepSeekValidator for RejectProValidator {
        async fn validate(&self, _: &SecretKey) -> Result<(), RedactedError> {
            Ok(())
        }

        async fn validate_model(
            &self,
            _: &SecretKey,
            model: DeepSeekModel,
        ) -> Result<(), RedactedError> {
            if model == DeepSeekModel::Pro {
                Err(RedactedError::unchanged(ErrorCode::InvalidApiKey))
            } else {
                Ok(())
            }
        }
    }

    struct DriftingValidator {
        config_path: PathBuf,
    }

    #[async_trait]
    impl DeepSeekValidator for DriftingValidator {
        async fn validate(&self, _: &SecretKey) -> Result<(), RedactedError> {
            std::fs::write(&self.config_path, "external='during-api-validation'\n")
                .map_err(|_| RedactedError::unchanged(ErrorCode::Unknown))
        }
    }

    struct DriftAfterApplyEnvironment {
        executable: PathBuf,
        config_path: PathBuf,
    }

    #[async_trait]
    impl CodexEnvironment for DriftAfterApplyEnvironment {
        async fn detect(&self) -> Result<CodexInstallation, RedactedError> {
            Ok(CodexInstallation {
                executable: self.executable.clone(),
                version: Version::new(0, 144, 0),
                running: false,
                codex_home: PathBuf::from("unused"),
            })
        }

        async fn verify_loaded(&self, _: &Path) -> Result<crate::CodexReadEvidence, RedactedError> {
            std::fs::write(&self.config_path, "external='drift'\n").unwrap();
            Err(RedactedError::unchanged(ErrorCode::CodexLaunchFailed))
        }

        async fn launch(&self, _: &Path) -> Result<(), RedactedError> {
            unreachable!()
        }
    }
    #[derive(Clone, Default)]
    struct Credentials {
        exists: Arc<AtomicBool>,
    }
    #[async_trait]
    impl SecureCredentialStore for Credentials {
        async fn put(&self, _: &SecretKey) -> Result<(), RedactedError> {
            self.exists.store(true, Ordering::SeqCst);
            Ok(())
        }
        async fn verify_helper_access(&self, _: &SecretKey) -> Result<(), RedactedError> {
            if self.exists.load(Ordering::SeqCst) {
                Ok(())
            } else {
                Err(RedactedError::unchanged(ErrorCode::SecureStoreUnavailable))
            }
        }
        async fn exists(&self) -> Result<bool, RedactedError> {
            Ok(self.exists.load(Ordering::SeqCst))
        }
        async fn read_for_helper(&self) -> Result<SecretKey, RedactedError> {
            SecretKey::new(b"test".to_vec())
        }
        async fn delete(&self) -> Result<(), RedactedError> {
            self.exists.store(false, Ordering::SeqCst);
            Ok(())
        }
        async fn prepare_replacement(&self, _: Uuid) -> Result<bool, RedactedError> {
            Ok(self.exists.load(Ordering::SeqCst))
        }
        async fn rollback_replacement(&self, _: Uuid) -> Result<(), RedactedError> {
            self.exists.store(false, Ordering::SeqCst);
            Ok(())
        }
        async fn commit_replacement(&self, _: Uuid) -> Result<(), RedactedError> {
            Ok(())
        }
    }

    #[derive(Clone, Default)]
    struct VersionedCredentials {
        value: Arc<StdMutex<Option<Vec<u8>>>>,
        rollback: Arc<StdMutex<std::collections::BTreeMap<Uuid, Option<Vec<u8>>>>>,
        fail_helper_verify: Arc<AtomicBool>,
        fail_commit: Arc<AtomicBool>,
        committed: Arc<StdMutex<BTreeSet<Uuid>>>,
    }

    impl VersionedCredentials {
        fn current(&self) -> Option<Vec<u8>> {
            self.value.lock().unwrap().clone()
        }

        fn rollback_value(&self) -> Option<Vec<u8>> {
            self.rollback
                .lock()
                .unwrap()
                .values()
                .next()
                .cloned()
                .flatten()
        }

        fn has_rollback(&self, operation_id: Uuid) -> bool {
            self.rollback.lock().unwrap().contains_key(&operation_id)
        }
    }

    #[async_trait]
    impl SecureCredentialStore for VersionedCredentials {
        async fn put(&self, key: &SecretKey) -> Result<(), RedactedError> {
            *self.value.lock().unwrap() = Some(key.expose().to_vec());
            Ok(())
        }

        async fn verify_helper_access(&self, expected: &SecretKey) -> Result<(), RedactedError> {
            if !self.fail_helper_verify.load(Ordering::SeqCst)
                && self.current().as_deref() == Some(expected.expose())
            {
                Ok(())
            } else {
                Err(RedactedError::unchanged(ErrorCode::SecureStoreUnavailable))
            }
        }

        async fn exists(&self) -> Result<bool, RedactedError> {
            Ok(self.value.lock().unwrap().is_some())
        }

        async fn read_for_helper(&self) -> Result<SecretKey, RedactedError> {
            let value = self
                .current()
                .ok_or_else(|| RedactedError::unchanged(ErrorCode::SecureStoreUnavailable))?;
            SecretKey::new(value)
        }

        async fn delete(&self) -> Result<(), RedactedError> {
            *self.value.lock().unwrap() = None;
            Ok(())
        }
        async fn prepare_replacement(&self, operation_id: Uuid) -> Result<bool, RedactedError> {
            if let Some(previous) = self.rollback.lock().unwrap().get(&operation_id) {
                return Ok(previous.is_some());
            }
            let current = self.current();
            let existed = current.is_some();
            self.rollback.lock().unwrap().insert(operation_id, current);
            Ok(existed)
        }
        async fn rollback_replacement(&self, operation_id: Uuid) -> Result<(), RedactedError> {
            let previous = self
                .rollback
                .lock()
                .unwrap()
                .remove(&operation_id)
                .ok_or_else(|| RedactedError::unchanged(ErrorCode::SecureStoreUnavailable))?;
            *self.value.lock().unwrap() = previous;
            Ok(())
        }
        async fn commit_replacement(&self, operation_id: Uuid) -> Result<(), RedactedError> {
            if self.fail_commit.load(Ordering::SeqCst) {
                return Err(RedactedError::unchanged(ErrorCode::SecureStoreUnavailable));
            }
            self.rollback.lock().unwrap().remove(&operation_id);
            self.committed.lock().unwrap().insert(operation_id);
            Ok(())
        }
        async fn finalize_replacement(&self, operation_id: Uuid) -> Result<(), RedactedError> {
            self.committed.lock().unwrap().remove(&operation_id);
            Ok(())
        }
        async fn replacement_status(
            &self,
            operation_id: Uuid,
        ) -> Result<CredentialReplacementStatus, RedactedError> {
            if self.committed.lock().unwrap().contains(&operation_id) {
                Ok(CredentialReplacementStatus::Committed)
            } else if self.rollback.lock().unwrap().contains_key(&operation_id) {
                Ok(CredentialReplacementStatus::Prepared)
            } else {
                Ok(CredentialReplacementStatus::Missing)
            }
        }
    }

    #[derive(Clone)]
    struct DriftOnDeleteCredentials {
        inner: VersionedCredentials,
        config_path: PathBuf,
    }

    #[async_trait]
    impl SecureCredentialStore for DriftOnDeleteCredentials {
        async fn put(&self, key: &SecretKey) -> Result<(), RedactedError> {
            self.inner.put(key).await
        }
        async fn verify_helper_access(&self, expected: &SecretKey) -> Result<(), RedactedError> {
            self.inner.verify_helper_access(expected).await
        }
        async fn exists(&self) -> Result<bool, RedactedError> {
            self.inner.exists().await
        }
        async fn read_for_helper(&self) -> Result<SecretKey, RedactedError> {
            self.inner.read_for_helper().await
        }
        async fn delete(&self) -> Result<(), RedactedError> {
            self.inner.delete().await?;
            std::fs::write(&self.config_path, "external='delete-race'\n")
                .map_err(|_| RedactedError::unchanged(ErrorCode::Unknown))
        }
        async fn prepare_replacement(&self, operation_id: Uuid) -> Result<bool, RedactedError> {
            self.inner.prepare_replacement(operation_id).await
        }
        async fn rollback_replacement(&self, operation_id: Uuid) -> Result<(), RedactedError> {
            self.inner.rollback_replacement(operation_id).await
        }
        async fn commit_replacement(&self, operation_id: Uuid) -> Result<(), RedactedError> {
            self.inner.commit_replacement(operation_id).await
        }
    }

    #[tokio::test]
    async fn helper_readback_failure_rolls_back_before_config_write() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal_dir = root.path().join("journal");
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let original = b"model='official'\n";
        std::fs::write(codex_home.join("config.toml"), original).unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let credentials = VersionedCredentials::default();
        credentials.fail_helper_verify.store(true, Ordering::SeqCst);
        let journal = FileOperationJournal::new(journal_dir);

        let error = ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: false,
            },
            Validator,
            credentials.clone(),
            ConfigTransaction::new(NativeConfigFilesystem::new(codex_home.clone(), data)),
            journal.clone(),
        )
        .execute(
            SecretKey::new(b"new-secret".to_vec()).unwrap(),
            &helper,
            Arc::new(|_, _, _| {}),
        )
        .await
        .unwrap_err();

        assert_eq!(error.code, ErrorCode::SecureStoreUnavailable);
        assert_eq!(error.config_impact, ConfigImpact::RolledBack);
        assert_eq!(
            std::fs::read(codex_home.join("config.toml")).unwrap(),
            original
        );
        assert_eq!(credentials.current(), None);
        assert_eq!(
            journal.current().await.unwrap().unwrap().terminal,
            Some(OperationTerminalState::RolledBack)
        );
    }

    #[tokio::test]
    async fn launch_failure_rolls_back_config() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal_dir = root.path().join("journal");
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(codex_home.join("config.toml"), "model='official'\n").unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let service = ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: true,
            },
            Validator,
            Credentials::default(),
            ConfigTransaction::new(NativeConfigFilesystem::new(codex_home.clone(), data)),
            FileOperationJournal::new(journal_dir),
        );
        let error = service
            .execute(
                SecretKey::new(b"secret".to_vec()).unwrap(),
                &helper,
                Arc::new(|_, _, _| {}),
            )
            .await
            .unwrap_err();
        assert_eq!(error.config_impact, ConfigImpact::RolledBack);
        assert_eq!(
            std::fs::read_to_string(codex_home.join("config.toml")).unwrap(),
            "model='official'\n"
        );
    }

    #[tokio::test]
    async fn detection_failure_is_terminal_and_reports_failed_progress() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal_dir = root.path().join("journal");
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let event_sink = events.clone();
        let journal = FileOperationJournal::new(journal_dir);
        let service = ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: true,
                fail_launch: false,
            },
            Validator,
            Credentials::default(),
            ConfigTransaction::new(NativeConfigFilesystem::new(codex_home, data)),
            journal.clone(),
        );
        let error = service
            .execute(
                SecretKey::new(b"secret".to_vec()).unwrap(),
                &helper,
                Arc::new(move |_, phase, status| {
                    event_sink.lock().unwrap().push((phase, status));
                }),
            )
            .await
            .unwrap_err();
        assert_eq!(error.config_impact, ConfigImpact::RolledBack);
        assert_eq!(
            journal.current().await.unwrap().unwrap().terminal,
            Some(OperationTerminalState::RolledBack)
        );
        assert!(
            events
                .lock()
                .unwrap()
                .contains(&(OperationPhase::DetectEnvironment, "failed"))
        );
    }

    #[tokio::test]
    async fn one_click_restore_restores_every_managed_field_and_deletes_key() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal_dir = root.path().join("journal");
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(codex_home.join("config.toml"), "model='official'\n").unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let credentials = Credentials::default();
        let journal = FileOperationJournal::new(journal_dir);
        let filesystem = NativeConfigFilesystem::new(codex_home.clone(), data);
        let connect = ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: false,
            },
            Validator,
            credentials.clone(),
            ConfigTransaction::new(filesystem.clone()),
            journal.clone(),
        );
        connect
            .execute(
                SecretKey::new(b"secret".to_vec()).unwrap(),
                &helper,
                Arc::new(|_, _, _| {}),
            )
            .await
            .unwrap();
        let restore = RestoreDeepSeek::new(
            credentials.clone(),
            ConfigTransaction::new(filesystem),
            journal,
        );
        let complete = restore
            .execute(false, Arc::new(|_, _, _| {}))
            .await
            .unwrap();
        assert!(complete.key_deleted);
        assert!(complete.configuration_verified);
        assert!(!complete.external_changes_overwritten);
        assert!(!credentials.exists().await.unwrap());
        assert_eq!(
            restore.journal.current().await.unwrap().unwrap().terminal,
            Some(OperationTerminalState::RolledBack)
        );
    }

    #[tokio::test]
    async fn managed_external_change_requires_one_confirmation_and_preserves_unmanaged_config() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal = FileOperationJournal::new(root.path().join("journal"));
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let config_path = codex_home.join("config.toml");
        let auth_path = codex_home.join("auth.json");
        let auth_bytes = br#"{"auth_mode":"chatgpt","marker":"unchanged"}"#;
        std::fs::write(
            &config_path,
            "model='official'\n[mcp_servers.keep]\ncommand='before'\n",
        )
        .unwrap();
        std::fs::write(&auth_path, auth_bytes).unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let credentials = Credentials::default();
        let filesystem = NativeConfigFilesystem::new(codex_home, data);
        ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: false,
            },
            Validator,
            credentials.clone(),
            ConfigTransaction::new(filesystem.clone()),
            journal.clone(),
        )
        .execute(
            SecretKey::new(b"secret".to_vec()).unwrap(),
            &helper,
            Arc::new(|_, _, _| {}),
        )
        .await
        .unwrap();

        let mut changed: toml_edit::DocumentMut = std::fs::read_to_string(&config_path)
            .unwrap()
            .parse()
            .unwrap();
        changed["model"] = toml_edit::value("external-model");
        changed["mcp_servers"]["keep"]["command"] = toml_edit::value("after");
        std::fs::write(&config_path, changed.to_string()).unwrap();
        let unchanged_bytes = std::fs::read(&config_path).unwrap();
        let restore = RestoreDeepSeek::new(
            credentials.clone(),
            ConfigTransaction::new(filesystem),
            journal,
        );
        let preview = restore.preview().await.unwrap();
        assert_eq!(preview.mode, RestoreMode::ConfirmExternalChange);

        let error = restore
            .execute(false, Arc::new(|_, _, _| {}))
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::ExternalConflict);
        assert_eq!(error.config_impact, ConfigImpact::Unchanged);
        assert_eq!(std::fs::read(&config_path).unwrap(), unchanged_bytes);
        assert!(credentials.exists().await.unwrap());

        let outcome = restore.execute(true, Arc::new(|_, _, _| {})).await.unwrap();
        assert!(outcome.configuration_verified);
        assert!(outcome.external_changes_overwritten);
        assert!(outcome.key_deleted);
        let restored = std::fs::read_to_string(config_path).unwrap();
        let restored_document: toml_edit::DocumentMut = restored.parse().unwrap();
        assert_eq!(restored_document["model"].as_str(), Some("official"));
        assert_eq!(
            restored_document["mcp_servers"]["keep"]["command"].as_str(),
            Some("after")
        );
        assert!(!restored.contains("deepseek"));
        assert_eq!(std::fs::read(auth_path).unwrap(), auth_bytes);
        let restore_record = restore.journal.current().await.unwrap().unwrap();
        assert_eq!(
            restore_record.restore_mode,
            Some(RestoreMode::ConfirmExternalChange)
        );
        assert!(restore_record.restore_external_change_confirmed);
    }

    #[tokio::test]
    async fn p0_second_connect_preserves_initial_committed_baseline() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal_dir = root.path().join("journal");
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let original = b"model='official'\n";
        std::fs::write(codex_home.join("config.toml"), original).unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let credentials = VersionedCredentials::default();
        let journal = FileOperationJournal::new(journal_dir);
        let filesystem = NativeConfigFilesystem::new(codex_home, data);

        let first = ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: false,
            },
            Validator,
            credentials.clone(),
            ConfigTransaction::new(filesystem.clone()),
            journal.clone(),
        );
        first
            .execute(
                SecretKey::new(b"first-secret".to_vec()).unwrap(),
                &helper,
                Arc::new(|_, _, _| {}),
            )
            .await
            .unwrap();

        let second = ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: false,
            },
            Validator,
            credentials.clone(),
            ConfigTransaction::new(filesystem),
            journal.clone(),
        );
        second
            .execute(
                SecretKey::new(b"replacement-secret".to_vec()).unwrap(),
                &helper,
                Arc::new(|_, _, _| {}),
            )
            .await
            .unwrap();

        let current = journal.current().await.unwrap().unwrap();
        let baseline = journal.load_snapshot(current.operation_id).await.unwrap();
        assert_eq!(
            baseline.config_bytes.as_deref(),
            Some(original.as_slice()),
            "a repeat connect must keep the pre-codexhero configuration as the restore baseline"
        );
    }

    #[tokio::test]
    async fn v3_switch_model_reuses_saved_key_and_updates_only_the_selected_model() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal_dir = root.path().join("journal");
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(codex_home.join("config.toml"), "model='official'\n").unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let credentials = VersionedCredentials::default();
        let journal = FileOperationJournal::new(journal_dir);
        let filesystem = NativeConfigFilesystem::new(codex_home.clone(), data);

        ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: false,
            },
            Validator,
            credentials.clone(),
            ConfigTransaction::new(filesystem.clone()),
            journal.clone(),
        )
        .execute_action(
            ConnectAction::Connect,
            DeepSeekModel::Pro,
            Some(SecretKey::new(b"saved-secret".to_vec()).unwrap()),
            &helper,
            Arc::new(|_, _, _| {}),
        )
        .await
        .unwrap();
        assert_eq!(
            ConfigTransaction::new(filesystem.clone())
                .current_deepseek_model()
                .unwrap(),
            Some(DeepSeekModel::Pro)
        );

        let outcome = ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: false,
            },
            Validator,
            credentials.clone(),
            ConfigTransaction::new(filesystem.clone()),
            journal,
        )
        .execute_action(
            ConnectAction::SwitchModel,
            DeepSeekModel::Flash,
            None,
            &helper,
            Arc::new(|_, _, _| {}),
        )
        .await
        .unwrap();

        assert_eq!(outcome.codex_evidence.model, DeepSeekModel::Flash.as_str());
        assert_eq!(
            ConfigTransaction::new(filesystem)
                .current_deepseek_model()
                .unwrap(),
            Some(DeepSeekModel::Flash)
        );
        assert_eq!(
            credentials.current().as_deref(),
            Some(b"saved-secret".as_slice())
        );
    }

    #[tokio::test]
    async fn v3_replace_key_keeps_the_verified_current_model() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal_dir = root.path().join("journal");
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(codex_home.join("config.toml"), "model='official'\n").unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let credentials = VersionedCredentials::default();
        let journal = FileOperationJournal::new(journal_dir);
        let filesystem = NativeConfigFilesystem::new(codex_home, data);

        ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: false,
            },
            Validator,
            credentials.clone(),
            ConfigTransaction::new(filesystem.clone()),
            journal.clone(),
        )
        .execute_action(
            ConnectAction::Connect,
            DeepSeekModel::Pro,
            Some(SecretKey::new(b"old-secret".to_vec()).unwrap()),
            &helper,
            Arc::new(|_, _, _| {}),
        )
        .await
        .unwrap();

        ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: false,
            },
            Validator,
            credentials.clone(),
            ConfigTransaction::new(filesystem.clone()),
            journal,
        )
        .execute_action(
            ConnectAction::ReplaceKey,
            DeepSeekModel::Flash,
            Some(SecretKey::new(b"new-secret".to_vec()).unwrap()),
            &helper,
            Arc::new(|_, _, _| {}),
        )
        .await
        .unwrap();

        assert_eq!(
            ConfigTransaction::new(filesystem)
                .current_deepseek_model()
                .unwrap(),
            Some(DeepSeekModel::Pro),
            "key replacement must ignore a stale requested model and retain the verified current model"
        );
        assert_eq!(
            credentials.current().as_deref(),
            Some(b"new-secret".as_slice())
        );
    }

    #[tokio::test]
    async fn v3_failed_model_switch_preserves_current_model_and_saved_key() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal_dir = root.path().join("journal");
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(codex_home.join("config.toml"), "model='official'\n").unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let credentials = VersionedCredentials::default();
        let journal = FileOperationJournal::new(journal_dir);
        let filesystem = NativeConfigFilesystem::new(codex_home.clone(), data);

        ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: false,
            },
            Validator,
            credentials.clone(),
            ConfigTransaction::new(filesystem.clone()),
            journal.clone(),
        )
        .execute_action(
            ConnectAction::Connect,
            DeepSeekModel::Flash,
            Some(SecretKey::new(b"saved-secret".to_vec()).unwrap()),
            &helper,
            Arc::new(|_, _, _| {}),
        )
        .await
        .unwrap();
        let connected_config = std::fs::read(codex_home.join("config.toml")).unwrap();

        let error = ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: false,
            },
            RejectProValidator,
            credentials.clone(),
            ConfigTransaction::new(filesystem.clone()),
            journal,
        )
        .execute_action(
            ConnectAction::SwitchModel,
            DeepSeekModel::Pro,
            None,
            &helper,
            Arc::new(|_, _, _| {}),
        )
        .await
        .unwrap_err();

        assert_eq!(error.config_impact, ConfigImpact::RolledBack);
        assert_eq!(
            std::fs::read(codex_home.join("config.toml")).unwrap(),
            connected_config
        );
        assert_eq!(
            ConfigTransaction::new(filesystem)
                .current_deepseek_model()
                .unwrap(),
            Some(DeepSeekModel::Flash)
        );
        assert_eq!(
            credentials.current().as_deref(),
            Some(b"saved-secret".as_slice())
        );
    }

    #[tokio::test]
    async fn p0_failed_key_replacement_restores_previous_key() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal_dir = root.path().join("journal");
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(codex_home.join("config.toml"), "model='official'\n").unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let credentials = VersionedCredentials::default();
        let journal = FileOperationJournal::new(journal_dir);
        let filesystem = NativeConfigFilesystem::new(codex_home.clone(), data);

        ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: false,
            },
            Validator,
            credentials.clone(),
            ConfigTransaction::new(filesystem.clone()),
            journal.clone(),
        )
        .execute(
            SecretKey::new(b"old-secret".to_vec()).unwrap(),
            &helper,
            Arc::new(|_, _, _| {}),
        )
        .await
        .unwrap();
        let connected_config = std::fs::read(codex_home.join("config.toml")).unwrap();

        let error = ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: true,
            },
            Validator,
            credentials.clone(),
            ConfigTransaction::new(filesystem),
            journal,
        )
        .execute(
            SecretKey::new(b"replacement-secret".to_vec()).unwrap(),
            &helper,
            Arc::new(|_, _, _| {}),
        )
        .await
        .unwrap_err();

        assert_eq!(error.config_impact, ConfigImpact::RolledBack);
        assert_eq!(
            std::fs::read(codex_home.join("config.toml")).unwrap(),
            connected_config,
            "failed replacement must preserve the previously committed DeepSeek configuration"
        );
        assert_eq!(
            credentials.current().as_deref(),
            Some(b"old-secret".as_slice()),
            "rollback after replacing a key must restore the previously committed credential"
        );
    }

    #[tokio::test]
    async fn p0_unfinished_journal_record_rejects_new_connect() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal_dir = root.path().join("journal");
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(codex_home.join("config.toml"), "model='official'\n").unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let journal = FileOperationJournal::new(journal_dir);
        let unfinished = OperationRecord {
            operation_id: Uuid::new_v4(),
            operation_kind: OperationKind::Connect,
            updated_at_epoch_ms: 1_786_600_000_000,
            phase: OperationPhase::ValidateApiKey,
            terminal: None,
            snapshot_sha256: None,
            rollback_snapshot_sha256: None,
            previous_committed_operation_id: None,
            credential_existed_before: None,
            credential_backup_pending: false,
            credential_operation_state: CredentialOperationState::NotStarted,
            config_write_state: ConfigWriteState::NotStarted,
            config_resource_state: ResourceWriteState::NotStarted,
            models_resource_state: ResourceWriteState::NotStarted,
            config_before_sha256: None,
            models_before_sha256: None,
            config_after_sha256: None,
            models_after_sha256: None,
            restore_source_operation_id: None,
            restore_mode: None,
            restore_external_change_confirmed: false,
            restore_selected_fields: Vec::new(),
            restore_key_delete_requested: false,
            restore_key_deleted: false,
            written: None,
            diagnostic_id: None,
        };
        journal.save(&unfinished).await.unwrap();

        let error = ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: false,
            },
            Validator,
            Credentials::default(),
            ConfigTransaction::new(NativeConfigFilesystem::new(codex_home, data)),
            journal.clone(),
        )
        .execute(
            SecretKey::new(b"secret".to_vec()).unwrap(),
            &helper,
            Arc::new(|_, _, _| {}),
        )
        .await
        .unwrap_err();

        assert_eq!(error.code, ErrorCode::OperationInProgress);
        assert_eq!(
            journal.current().await.unwrap().unwrap().operation_id,
            unfinished.operation_id,
            "rejecting a new connect must leave the unfinished operation intact"
        );
    }

    #[tokio::test]
    async fn recovery_after_first_connect_crash_restores_config_and_removes_key() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal = FileOperationJournal::new(root.path().join("journal"));
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let original = b"model='official'\n";
        std::fs::write(codex_home.join("config.toml"), original).unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let filesystem = NativeConfigFilesystem::new(codex_home.clone(), data);
        let config = ConfigTransaction::new(filesystem.clone());
        let rollback_snapshot = config.capture().unwrap();
        let credentials = VersionedCredentials::default();
        let operation_id = Uuid::new_v4();
        assert!(!credentials.prepare_replacement(operation_id).await.unwrap());
        credentials
            .put(&SecretKey::new(b"new-secret".to_vec()).unwrap())
            .await
            .unwrap();
        let written = config.apply(&helper).unwrap();
        let applied = config.capture().unwrap();

        journal
            .save_rollback_snapshot(operation_id, &rollback_snapshot)
            .await
            .unwrap();
        let record = OperationRecord {
            operation_id,
            operation_kind: OperationKind::Connect,
            updated_at_epoch_ms: 1_786_600_000_000,
            phase: OperationPhase::ApplyAndVerify,
            terminal: None,
            snapshot_sha256: None,
            rollback_snapshot_sha256: Some(snapshot_digest(&rollback_snapshot).unwrap()),
            previous_committed_operation_id: None,
            credential_existed_before: Some(false),
            credential_backup_pending: true,
            credential_operation_state: CredentialOperationState::ActiveWritten,
            config_write_state: ConfigWriteState::Applied,
            config_resource_state: ResourceWriteState::Applied,
            models_resource_state: ResourceWriteState::Applied,
            config_before_sha256: rollback_snapshot.config_sha256.clone(),
            models_before_sha256: rollback_snapshot.models_sha256.clone(),
            config_after_sha256: applied.config_sha256,
            models_after_sha256: applied.models_sha256,
            restore_source_operation_id: None,
            restore_mode: None,
            restore_external_change_confirmed: false,
            restore_selected_fields: Vec::new(),
            restore_key_delete_requested: false,
            restore_key_deleted: false,
            written: Some(written),
            diagnostic_id: None,
        };
        journal.save(&record).await.unwrap();

        let terminal = RecoverDeepSeek::new(
            credentials.clone(),
            ConfigTransaction::new(filesystem),
            journal.clone(),
        )
        .execute()
        .await
        .unwrap();

        assert_eq!(terminal, Some(OperationTerminalState::RolledBack));
        assert_eq!(
            std::fs::read(codex_home.join("config.toml")).unwrap(),
            original
        );
        assert_eq!(credentials.current(), None);
        assert_eq!(credentials.rollback_value(), None);
        assert_eq!(
            journal.current().await.unwrap().unwrap().terminal,
            Some(OperationTerminalState::RolledBack)
        );
    }

    #[tokio::test]
    async fn recovery_after_replacement_crash_restores_previous_commit_and_key() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal = FileOperationJournal::new(root.path().join("journal"));
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(codex_home.join("config.toml"), "model='official'\n").unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let filesystem = NativeConfigFilesystem::new(codex_home.clone(), data);
        let credentials = VersionedCredentials::default();

        ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: false,
            },
            Validator,
            credentials.clone(),
            ConfigTransaction::new(filesystem.clone()),
            journal.clone(),
        )
        .execute(
            SecretKey::new(b"old-secret".to_vec()).unwrap(),
            &helper,
            Arc::new(|_, _, _| {}),
        )
        .await
        .unwrap();
        let previous = journal.current().await.unwrap().unwrap();
        let connected_config = std::fs::read(codex_home.join("config.toml")).unwrap();

        let config = ConfigTransaction::new(filesystem.clone());
        let rollback_snapshot = config.capture().unwrap();
        let operation_id = Uuid::new_v4();
        assert!(credentials.prepare_replacement(operation_id).await.unwrap());
        credentials
            .put(&SecretKey::new(b"replacement-secret".to_vec()).unwrap())
            .await
            .unwrap();
        let written = config.apply(&helper).unwrap();
        let applied = config.capture().unwrap();
        journal
            .save_rollback_snapshot(operation_id, &rollback_snapshot)
            .await
            .unwrap();
        journal
            .save(&OperationRecord {
                operation_id,
                operation_kind: OperationKind::Connect,
                updated_at_epoch_ms: 1_786_600_000_001,
                phase: OperationPhase::OpenCodex,
                terminal: None,
                snapshot_sha256: previous.snapshot_sha256.clone(),
                rollback_snapshot_sha256: Some(snapshot_digest(&rollback_snapshot).unwrap()),
                previous_committed_operation_id: Some(previous.operation_id),
                credential_existed_before: Some(true),
                credential_backup_pending: true,
                credential_operation_state: CredentialOperationState::ActiveWritten,
                config_write_state: ConfigWriteState::Applied,
                config_resource_state: ResourceWriteState::Applied,
                models_resource_state: ResourceWriteState::Applied,
                config_before_sha256: rollback_snapshot.config_sha256.clone(),
                models_before_sha256: rollback_snapshot.models_sha256.clone(),
                config_after_sha256: applied.config_sha256,
                models_after_sha256: applied.models_sha256,
                restore_source_operation_id: None,
                restore_mode: None,
                restore_external_change_confirmed: false,
                restore_selected_fields: Vec::new(),
                restore_key_delete_requested: false,
                restore_key_deleted: false,
                written: Some(written),
                diagnostic_id: None,
            })
            .await
            .unwrap();

        let terminal = RecoverDeepSeek::new(
            credentials.clone(),
            ConfigTransaction::new(filesystem),
            journal.clone(),
        )
        .execute()
        .await
        .unwrap();

        assert_eq!(terminal, Some(OperationTerminalState::RolledBack));
        assert_eq!(
            std::fs::read(codex_home.join("config.toml")).unwrap(),
            connected_config
        );
        assert_eq!(
            credentials.current().as_deref(),
            Some(b"old-secret".as_slice())
        );
        assert_eq!(credentials.rollback_value(), None);
        assert_eq!(
            journal.current().await.unwrap().unwrap().operation_id,
            previous.operation_id,
            "recovery must restore the last committed record as the active baseline"
        );
    }

    #[tokio::test]
    async fn corrupt_rollback_snapshot_stops_in_needs_attention_without_writing() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal = FileOperationJournal::new(root.path().join("journal"));
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(codex_home.join("config.toml"), "model='official'\n").unwrap();
        let filesystem = NativeConfigFilesystem::new(codex_home.clone(), data);
        let snapshot = ConfigTransaction::new(filesystem.clone())
            .capture()
            .unwrap();
        let operation_id = Uuid::new_v4();
        journal
            .save_rollback_snapshot(operation_id, &snapshot)
            .await
            .unwrap();
        journal
            .save(&OperationRecord {
                operation_id,
                operation_kind: OperationKind::Connect,
                updated_at_epoch_ms: 1_786_600_000_000,
                phase: OperationPhase::ApplyAndVerify,
                terminal: None,
                snapshot_sha256: None,
                rollback_snapshot_sha256: Some("tampered".into()),
                previous_committed_operation_id: None,
                credential_existed_before: Some(false),
                credential_backup_pending: false,
                credential_operation_state: CredentialOperationState::NotStarted,
                config_write_state: ConfigWriteState::Applied,
                config_resource_state: ResourceWriteState::Applied,
                models_resource_state: ResourceWriteState::Applied,
                config_before_sha256: snapshot.config_sha256.clone(),
                models_before_sha256: snapshot.models_sha256.clone(),
                config_after_sha256: Some("tampered-config".into()),
                models_after_sha256: Some("tampered-models".into()),
                restore_source_operation_id: None,
                restore_mode: None,
                restore_external_change_confirmed: false,
                restore_selected_fields: Vec::new(),
                restore_key_delete_requested: false,
                restore_key_deleted: false,
                written: None,
                diagnostic_id: None,
            })
            .await
            .unwrap();
        let externally_changed = b"external='must-stay'\n";
        std::fs::write(codex_home.join("config.toml"), externally_changed).unwrap();

        let error = RecoverDeepSeek::new(
            VersionedCredentials::default(),
            ConfigTransaction::new(filesystem),
            journal.clone(),
        )
        .execute()
        .await
        .unwrap_err();

        assert_eq!(error.config_impact, ConfigImpact::NeedsAttention);
        assert_eq!(
            std::fs::read(codex_home.join("config.toml")).unwrap(),
            externally_changed,
            "a corrupt snapshot must never trigger an automatic write"
        );
        assert_eq!(
            journal.current().await.unwrap().unwrap().terminal,
            Some(OperationTerminalState::NeedsAttention)
        );
    }

    #[tokio::test]
    async fn committed_recovery_removes_stale_credential_backup_before_returning() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal = FileOperationJournal::new(root.path().join("journal"));
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let credentials = VersionedCredentials::default();
        credentials
            .put(&SecretKey::new(b"active-secret".to_vec()).unwrap())
            .await
            .unwrap();
        let operation_id = Uuid::new_v4();
        assert!(credentials.prepare_replacement(operation_id).await.unwrap());
        journal
            .save(&OperationRecord {
                operation_id,
                operation_kind: OperationKind::Connect,
                updated_at_epoch_ms: 1_786_600_000_000,
                phase: OperationPhase::OpenCodex,
                terminal: Some(OperationTerminalState::Committed),
                snapshot_sha256: Some("baseline".into()),
                rollback_snapshot_sha256: Some("rollback".into()),
                previous_committed_operation_id: None,
                credential_existed_before: Some(true),
                credential_backup_pending: true,
                credential_operation_state: CredentialOperationState::CleanupPending,
                config_write_state: ConfigWriteState::Applied,
                config_resource_state: ResourceWriteState::Applied,
                models_resource_state: ResourceWriteState::Applied,
                config_before_sha256: Some("before-config".into()),
                models_before_sha256: Some("before-models".into()),
                config_after_sha256: Some("after-config".into()),
                models_after_sha256: Some("after-models".into()),
                restore_source_operation_id: None,
                restore_mode: None,
                restore_external_change_confirmed: false,
                restore_selected_fields: Vec::new(),
                restore_key_delete_requested: false,
                restore_key_deleted: false,
                written: Some(ManagedConfigValues::empty()),
                diagnostic_id: None,
            })
            .await
            .unwrap();

        let terminal = RecoverDeepSeek::new(
            credentials.clone(),
            ConfigTransaction::new(NativeConfigFilesystem::new(codex_home, data)),
            journal.clone(),
        )
        .execute()
        .await
        .unwrap();

        assert_eq!(terminal, Some(OperationTerminalState::Committed));
        assert_eq!(
            credentials.current().as_deref(),
            Some(b"active-secret".as_slice())
        );
        assert_eq!(credentials.rollback_value(), None);
        assert!(
            !journal
                .current()
                .await
                .unwrap()
                .unwrap()
                .credential_backup_pending
        );
    }

    #[tokio::test]
    async fn p1_committed_tombstone_never_rolls_back_after_backup_cleanup_crash() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal = FileOperationJournal::new(root.path().join("journal"));
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let config_path = codex_home.join("config.toml");
        std::fs::write(&config_path, "external='after-commit'\n").unwrap();
        let credentials = VersionedCredentials::default();
        credentials
            .put(&SecretKey::new(b"active".to_vec()).unwrap())
            .await
            .unwrap();
        let operation_id = Uuid::new_v4();
        assert!(credentials.prepare_replacement(operation_id).await.unwrap());
        credentials.commit_replacement(operation_id).await.unwrap();
        journal
            .save(&OperationRecord {
                operation_id,
                operation_kind: OperationKind::Connect,
                updated_at_epoch_ms: 1_786_600_000_000,
                phase: OperationPhase::OpenCodex,
                terminal: Some(OperationTerminalState::Committed),
                snapshot_sha256: Some("baseline".into()),
                rollback_snapshot_sha256: Some("rollback".into()),
                previous_committed_operation_id: None,
                credential_existed_before: Some(true),
                credential_backup_pending: true,
                credential_operation_state: CredentialOperationState::CleanupPending,
                config_write_state: ConfigWriteState::Applied,
                config_resource_state: ResourceWriteState::Applied,
                models_resource_state: ResourceWriteState::Applied,
                config_before_sha256: Some("before".into()),
                models_before_sha256: None,
                config_after_sha256: Some("old-after".into()),
                models_after_sha256: None,
                restore_source_operation_id: None,
                restore_mode: None,
                restore_external_change_confirmed: false,
                restore_selected_fields: Vec::new(),
                restore_key_delete_requested: false,
                restore_key_deleted: false,
                written: Some(ManagedConfigValues::empty()),
                diagnostic_id: None,
            })
            .await
            .unwrap();
        let terminal = RecoverDeepSeek::new(
            credentials.clone(),
            ConfigTransaction::new(NativeConfigFilesystem::new(codex_home, data)),
            journal.clone(),
        )
        .execute()
        .await
        .unwrap();
        assert_eq!(terminal, Some(OperationTerminalState::Committed));
        assert_eq!(credentials.current().as_deref(), Some(b"active".as_slice()));
        assert_eq!(
            std::fs::read_to_string(config_path).unwrap(),
            "external='after-commit'\n"
        );
        assert!(
            !journal
                .current()
                .await
                .unwrap()
                .unwrap()
                .credential_backup_pending
        );
    }

    #[tokio::test]
    async fn p0_recovery_refuses_rollback_after_external_config_drift() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal = FileOperationJournal::new(root.path().join("journal"));
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(codex_home.join("config.toml"), "model='official'\n").unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let filesystem = NativeConfigFilesystem::new(codex_home.clone(), data);
        let config = ConfigTransaction::new(filesystem.clone());
        let before = config.capture().unwrap();
        let credentials = VersionedCredentials::default();
        let operation_id = Uuid::new_v4();
        assert!(!credentials.prepare_replacement(operation_id).await.unwrap());
        credentials
            .put(&SecretKey::new(b"new-secret".to_vec()).unwrap())
            .await
            .unwrap();
        let written = config.apply(&helper).unwrap();
        let after = config.capture().unwrap();
        journal
            .save_rollback_snapshot(operation_id, &before)
            .await
            .unwrap();
        journal
            .save(&OperationRecord {
                operation_id,
                operation_kind: OperationKind::Connect,
                updated_at_epoch_ms: 1_786_600_000_000,
                phase: OperationPhase::OpenCodex,
                terminal: None,
                snapshot_sha256: None,
                rollback_snapshot_sha256: Some(snapshot_digest(&before).unwrap()),
                previous_committed_operation_id: None,
                credential_existed_before: Some(false),
                credential_backup_pending: true,
                credential_operation_state: CredentialOperationState::ActiveWritten,
                config_write_state: ConfigWriteState::Applied,
                config_resource_state: ResourceWriteState::Applied,
                models_resource_state: ResourceWriteState::Applied,
                config_before_sha256: before.config_sha256,
                models_before_sha256: before.models_sha256,
                config_after_sha256: after.config_sha256,
                models_after_sha256: after.models_sha256,
                restore_source_operation_id: None,
                restore_mode: None,
                restore_external_change_confirmed: false,
                restore_selected_fields: Vec::new(),
                restore_key_delete_requested: false,
                restore_key_deleted: false,
                written: Some(written),
                diagnostic_id: None,
            })
            .await
            .unwrap();
        let external = b"external='must-survive'\n";
        std::fs::write(codex_home.join("config.toml"), external).unwrap();

        let error = RecoverDeepSeek::new(
            credentials.clone(),
            ConfigTransaction::new(filesystem),
            journal.clone(),
        )
        .execute()
        .await
        .unwrap_err();

        assert_eq!(error.config_impact, ConfigImpact::NeedsAttention);
        assert_eq!(
            std::fs::read(codex_home.join("config.toml")).unwrap(),
            external
        );
        assert!(credentials.has_rollback(operation_id));
        assert_eq!(
            journal.current().await.unwrap().unwrap().terminal,
            Some(OperationTerminalState::NeedsAttention)
        );
    }

    #[tokio::test]
    async fn p1_applied_config_drift_preserves_active_key_and_backup() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal = FileOperationJournal::new(root.path().join("journal"));
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let config_path = codex_home.join("config.toml");
        std::fs::write(&config_path, "model='official'\n").unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let credentials = VersionedCredentials::default();

        let error = ConnectDeepSeek::new(
            DriftAfterApplyEnvironment {
                executable: helper.clone(),
                config_path: config_path.clone(),
            },
            Validator,
            credentials.clone(),
            ConfigTransaction::new(NativeConfigFilesystem::new(codex_home, data)),
            journal.clone(),
        )
        .execute(
            SecretKey::new(b"new-secret".to_vec()).unwrap(),
            &helper,
            Arc::new(|_, _, _| {}),
        )
        .await
        .unwrap_err();

        assert_eq!(error.config_impact, ConfigImpact::NeedsAttention);
        assert_eq!(
            credentials.current().as_deref(),
            Some(b"new-secret".as_slice())
        );
        let record = journal.current().await.unwrap().unwrap();
        assert!(credentials.has_rollback(record.operation_id));
        assert!(record.credential_backup_pending);
        assert_eq!(
            record.terminal,
            Some(OperationTerminalState::NeedsAttention)
        );
        assert_eq!(
            std::fs::read_to_string(config_path).unwrap(),
            "external='drift'\n"
        );
    }

    #[tokio::test]
    async fn p1_api_validation_drift_is_detected_before_any_config_overwrite() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal = FileOperationJournal::new(root.path().join("journal"));
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let config_path = codex_home.join("config.toml");
        std::fs::write(&config_path, "model='official'\n").unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let credentials = VersionedCredentials::default();

        let error = ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: false,
            },
            DriftingValidator {
                config_path: config_path.clone(),
            },
            credentials.clone(),
            ConfigTransaction::new(NativeConfigFilesystem::new(codex_home, data)),
            journal.clone(),
        )
        .execute(
            SecretKey::new(b"new-secret".to_vec()).unwrap(),
            &helper,
            Arc::new(|_, _, _| {}),
        )
        .await
        .unwrap_err();

        assert_eq!(error.config_impact, ConfigImpact::RolledBack);
        assert_eq!(
            std::fs::read_to_string(config_path).unwrap(),
            "external='during-api-validation'\n"
        );
        assert_eq!(credentials.current(), None);
        assert_eq!(
            journal.current().await.unwrap().unwrap().terminal,
            Some(OperationTerminalState::RolledBack)
        );
    }

    #[tokio::test]
    async fn p0_credential_stage_recovery_never_rolls_back_unwritten_config() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal = FileOperationJournal::new(root.path().join("journal"));
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(codex_home.join("config.toml"), "model='official'\n").unwrap();
        let filesystem = NativeConfigFilesystem::new(codex_home.clone(), data);
        let before = ConfigTransaction::new(filesystem.clone())
            .capture()
            .unwrap();
        let credentials = VersionedCredentials::default();
        let operation_id = Uuid::new_v4();
        assert!(!credentials.prepare_replacement(operation_id).await.unwrap());
        credentials
            .put(&SecretKey::new(b"new-secret".to_vec()).unwrap())
            .await
            .unwrap();
        journal
            .save_rollback_snapshot(operation_id, &before)
            .await
            .unwrap();
        journal
            .save(&OperationRecord {
                operation_id,
                operation_kind: OperationKind::Connect,
                updated_at_epoch_ms: 1_786_600_000_000,
                phase: OperationPhase::ApplyAndVerify,
                terminal: None,
                snapshot_sha256: None,
                rollback_snapshot_sha256: Some(snapshot_digest(&before).unwrap()),
                previous_committed_operation_id: None,
                credential_existed_before: Some(false),
                credential_backup_pending: true,
                credential_operation_state: CredentialOperationState::ActiveWritten,
                config_write_state: ConfigWriteState::NotStarted,
                config_resource_state: ResourceWriteState::NotStarted,
                models_resource_state: ResourceWriteState::NotStarted,
                config_before_sha256: before.config_sha256,
                models_before_sha256: before.models_sha256,
                config_after_sha256: None,
                models_after_sha256: None,
                restore_source_operation_id: None,
                restore_mode: None,
                restore_external_change_confirmed: false,
                restore_selected_fields: Vec::new(),
                restore_key_delete_requested: false,
                restore_key_deleted: false,
                written: None,
                diagnostic_id: None,
            })
            .await
            .unwrap();
        let external = b"external='written-before-recovery'\n";
        std::fs::write(codex_home.join("config.toml"), external).unwrap();

        let terminal = RecoverDeepSeek::new(
            credentials.clone(),
            ConfigTransaction::new(filesystem),
            journal,
        )
        .execute()
        .await
        .unwrap();

        assert_eq!(terminal, Some(OperationTerminalState::RolledBack));
        assert_eq!(
            std::fs::read(codex_home.join("config.toml")).unwrap(),
            external
        );
        assert_eq!(credentials.current(), None);
        assert!(!credentials.has_rollback(operation_id));
    }

    #[tokio::test]
    async fn p0_credential_backups_are_isolated_by_operation_id() {
        let credentials = VersionedCredentials::default();
        credentials
            .put(&SecretKey::new(b"old-secret".to_vec()).unwrap())
            .await
            .unwrap();
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        assert!(credentials.prepare_replacement(first).await.unwrap());
        assert!(credentials.prepare_replacement(second).await.unwrap());
        assert!(credentials.has_rollback(first));
        assert!(credentials.has_rollback(second));
        credentials.commit_replacement(second).await.unwrap();
        assert!(credentials.has_rollback(first));
        assert!(!credentials.has_rollback(second));
        credentials
            .put(&SecretKey::new(b"new-secret".to_vec()).unwrap())
            .await
            .unwrap();
        credentials.rollback_replacement(first).await.unwrap();
        assert_eq!(
            credentials.current().as_deref(),
            Some(b"old-secret".as_slice())
        );
    }

    #[tokio::test]
    async fn p0_credential_cleanup_failure_is_not_reported_as_committed() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal = FileOperationJournal::new(root.path().join("journal"));
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(codex_home.join("config.toml"), "model='official'\n").unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let credentials = VersionedCredentials::default();
        credentials.fail_commit.store(true, Ordering::SeqCst);

        let error = ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: false,
            },
            Validator,
            credentials.clone(),
            ConfigTransaction::new(NativeConfigFilesystem::new(codex_home, data)),
            journal.clone(),
        )
        .execute(
            SecretKey::new(b"secret".to_vec()).unwrap(),
            &helper,
            Arc::new(|_, _, _| {}),
        )
        .await
        .unwrap_err();

        assert_eq!(error.config_impact, ConfigImpact::NeedsAttention);
        let record = journal.current().await.unwrap().unwrap();
        assert_eq!(record.terminal, None);
        assert_eq!(
            record.credential_operation_state,
            CredentialOperationState::CleanupPending
        );
        assert!(record.credential_backup_pending);

        credentials.fail_commit.store(false, Ordering::SeqCst);
        let recovered = RecoverDeepSeek::new(
            credentials,
            ConfigTransaction::new(NativeConfigFilesystem::new(
                root.path().join("codex"),
                root.path().join("data"),
            )),
            journal.clone(),
        )
        .execute()
        .await
        .unwrap();
        assert_eq!(recovered, Some(OperationTerminalState::Committed));
        assert_eq!(
            journal.current().await.unwrap().unwrap().terminal,
            Some(OperationTerminalState::Committed)
        );
    }

    #[tokio::test]
    async fn p0_restore_crash_resumes_without_destroying_connect_baseline() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal = FileOperationJournal::new(root.path().join("journal"));
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(codex_home.join("config.toml"), "model='official'\n").unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let filesystem = NativeConfigFilesystem::new(codex_home.clone(), data);
        let credentials = VersionedCredentials::default();
        ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: false,
            },
            Validator,
            credentials.clone(),
            ConfigTransaction::new(filesystem.clone()),
            journal.clone(),
        )
        .execute(
            SecretKey::new(b"secret".to_vec()).unwrap(),
            &helper,
            Arc::new(|_, _, _| {}),
        )
        .await
        .unwrap();
        let source = journal.current().await.unwrap().unwrap();
        let baseline = journal.load_snapshot(source.operation_id).await.unwrap();
        let written = source.written.clone().unwrap();
        let config = ConfigTransaction::new(filesystem.clone());
        let before = config.capture().unwrap();
        let selected: BTreeSet<_> = config
            .preview_restore(
                &baseline,
                &written,
                source.config_after_sha256.as_deref(),
                source.models_after_sha256.as_deref(),
            )
            .unwrap()
            .fields
            .into_iter()
            .map(|field| field.field)
            .collect();
        let preview = config
            .restore_all(
                &baseline,
                &written,
                source.config_after_sha256.as_deref(),
                source.models_after_sha256.as_deref(),
            )
            .unwrap();
        assert!(
            preview
                .fields
                .iter()
                .all(|field| field.current == field.before)
        );
        let after = config.capture().unwrap();
        let restore_id = Uuid::new_v4();
        journal
            .save_rollback_snapshot(restore_id, &before)
            .await
            .unwrap();
        journal
            .save(&OperationRecord {
                operation_id: restore_id,
                operation_kind: OperationKind::Restore,
                updated_at_epoch_ms: 1_786_600_000_000,
                phase: OperationPhase::ApplyAndVerify,
                terminal: None,
                snapshot_sha256: source.snapshot_sha256.clone(),
                rollback_snapshot_sha256: Some(snapshot_digest(&before).unwrap()),
                previous_committed_operation_id: Some(source.operation_id),
                credential_existed_before: None,
                credential_backup_pending: false,
                credential_operation_state: CredentialOperationState::NotStarted,
                config_write_state: ConfigWriteState::Applied,
                config_resource_state: ResourceWriteState::Applied,
                models_resource_state: ResourceWriteState::Applied,
                config_before_sha256: before.config_sha256,
                models_before_sha256: before.models_sha256,
                config_after_sha256: after.config_sha256,
                models_after_sha256: after.models_sha256,
                restore_source_operation_id: Some(source.operation_id),
                restore_mode: Some(RestoreMode::Direct),
                restore_external_change_confirmed: false,
                restore_selected_fields: selected.into_iter().collect(),
                restore_key_delete_requested: true,
                restore_key_deleted: false,
                written: Some(written),
                diagnostic_id: None,
            })
            .await
            .unwrap();

        let terminal = RecoverDeepSeek::new(
            credentials.clone(),
            ConfigTransaction::new(filesystem),
            journal.clone(),
        )
        .execute()
        .await
        .unwrap();

        assert_eq!(terminal, Some(OperationTerminalState::RolledBack));
        assert!(!credentials.exists().await.unwrap());
        assert_eq!(
            journal.load(source.operation_id).await.unwrap().terminal,
            Some(OperationTerminalState::Committed),
            "the original connection baseline must remain independently recoverable"
        );
    }

    #[tokio::test]
    async fn p0_restore_crash_before_write_reactivates_original_connection() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal = FileOperationJournal::new(root.path().join("journal"));
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(codex_home.join("config.toml"), "model='official'\n").unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let filesystem = NativeConfigFilesystem::new(codex_home, data);
        let credentials = VersionedCredentials::default();
        ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: false,
            },
            Validator,
            credentials.clone(),
            ConfigTransaction::new(filesystem.clone()),
            journal.clone(),
        )
        .execute(
            SecretKey::new(b"secret".to_vec()).unwrap(),
            &helper,
            Arc::new(|_, _, _| {}),
        )
        .await
        .unwrap();
        let source = journal.current().await.unwrap().unwrap();
        let before = ConfigTransaction::new(filesystem.clone())
            .capture()
            .unwrap();
        let restore_id = Uuid::new_v4();
        journal
            .save_rollback_snapshot(restore_id, &before)
            .await
            .unwrap();
        journal
            .save(&OperationRecord {
                operation_id: restore_id,
                operation_kind: OperationKind::Restore,
                updated_at_epoch_ms: 1_786_600_000_000,
                phase: OperationPhase::ApplyAndVerify,
                terminal: None,
                snapshot_sha256: source.snapshot_sha256.clone(),
                rollback_snapshot_sha256: Some(snapshot_digest(&before).unwrap()),
                previous_committed_operation_id: Some(source.operation_id),
                credential_existed_before: None,
                credential_backup_pending: false,
                credential_operation_state: CredentialOperationState::NotStarted,
                config_write_state: ConfigWriteState::NotStarted,
                config_resource_state: ResourceWriteState::NotStarted,
                models_resource_state: ResourceWriteState::NotStarted,
                config_before_sha256: before.config_sha256,
                models_before_sha256: before.models_sha256,
                config_after_sha256: None,
                models_after_sha256: None,
                restore_source_operation_id: Some(source.operation_id),
                restore_mode: Some(RestoreMode::Direct),
                restore_external_change_confirmed: false,
                restore_selected_fields: vec!["model".into()],
                restore_key_delete_requested: false,
                restore_key_deleted: false,
                written: source.written.clone(),
                diagnostic_id: None,
            })
            .await
            .unwrap();

        let terminal = RecoverDeepSeek::new(
            credentials,
            ConfigTransaction::new(filesystem),
            journal.clone(),
        )
        .execute()
        .await
        .unwrap();

        assert_eq!(terminal, Some(OperationTerminalState::RolledBack));
        assert_eq!(
            journal.current().await.unwrap().unwrap().operation_id,
            source.operation_id
        );
        assert_eq!(
            journal.load(restore_id).await.unwrap().terminal,
            Some(OperationTerminalState::RolledBack)
        );
    }

    #[tokio::test]
    async fn p1_models_first_crash_is_recognized_as_own_partial_write_and_rolled_back() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal = FileOperationJournal::new(root.path().join("journal"));
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(codex_home.join("config.toml"), "model='official'\n").unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let filesystem = NativeConfigFilesystem::new(codex_home.clone(), data);
        let config = ConfigTransaction::new(filesystem.clone());
        let before = config.capture().unwrap();
        let plan = config.plan_apply(&helper).unwrap();
        config.apply_models(&plan).unwrap();
        let credentials = VersionedCredentials::default();
        let operation_id = Uuid::new_v4();
        assert!(!credentials.prepare_replacement(operation_id).await.unwrap());
        credentials
            .put(&SecretKey::new(b"new-secret".to_vec()).unwrap())
            .await
            .unwrap();
        journal
            .save_rollback_snapshot(operation_id, &before)
            .await
            .unwrap();
        journal
            .save(&OperationRecord {
                operation_id,
                operation_kind: OperationKind::Connect,
                updated_at_epoch_ms: 1_786_600_000_000,
                phase: OperationPhase::ApplyAndVerify,
                terminal: None,
                snapshot_sha256: None,
                rollback_snapshot_sha256: Some(snapshot_digest(&before).unwrap()),
                previous_committed_operation_id: None,
                credential_existed_before: Some(false),
                credential_backup_pending: true,
                credential_operation_state: CredentialOperationState::ActiveWritten,
                config_write_state: ConfigWriteState::Applying,
                config_resource_state: ResourceWriteState::NotStarted,
                models_resource_state: ResourceWriteState::Applied,
                config_before_sha256: before.config_sha256.clone(),
                models_before_sha256: before.models_sha256.clone(),
                config_after_sha256: Some(plan.config_sha256),
                models_after_sha256: Some(plan.models_sha256),
                restore_source_operation_id: None,
                restore_mode: None,
                restore_external_change_confirmed: false,
                restore_selected_fields: Vec::new(),
                restore_key_delete_requested: false,
                restore_key_deleted: false,
                written: None,
                diagnostic_id: None,
            })
            .await
            .unwrap();

        let terminal = RecoverDeepSeek::new(
            credentials.clone(),
            ConfigTransaction::new(filesystem),
            journal,
        )
        .execute()
        .await
        .unwrap();
        assert_eq!(terminal, Some(OperationTerminalState::RolledBack));
        assert_eq!(
            std::fs::read(codex_home.join("config.toml")).unwrap(),
            before.config_bytes.unwrap()
        );
        assert_eq!(credentials.current(), None);
    }

    #[tokio::test]
    async fn p1_restore_delete_race_restores_key_and_marks_conflict() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal = FileOperationJournal::new(root.path().join("journal"));
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let config_path = codex_home.join("config.toml");
        std::fs::write(&config_path, "model='official'\n").unwrap();
        let helper = root.path().join("helper");
        std::fs::write(&helper, "binary").unwrap();
        let filesystem = NativeConfigFilesystem::new(codex_home, data);
        let inner = VersionedCredentials::default();
        ConnectDeepSeek::new(
            Environment {
                executable: helper.clone(),
                fail_detect: false,
                fail_launch: false,
            },
            Validator,
            inner.clone(),
            ConfigTransaction::new(filesystem.clone()),
            journal.clone(),
        )
        .execute(
            SecretKey::new(b"secret".to_vec()).unwrap(),
            &helper,
            Arc::new(|_, _, _| {}),
        )
        .await
        .unwrap();
        let credentials = DriftOnDeleteCredentials {
            inner: inner.clone(),
            config_path: config_path.clone(),
        };
        let restore = RestoreDeepSeek::new(
            credentials,
            ConfigTransaction::new(filesystem),
            journal.clone(),
        );
        let error = restore
            .execute(false, Arc::new(|_, _, _| {}))
            .await
            .unwrap_err();

        assert_eq!(error.code, ErrorCode::ExternalConflict);
        assert_eq!(inner.current().as_deref(), Some(b"secret".as_slice()));
        assert_eq!(
            std::fs::read_to_string(config_path).unwrap(),
            "external='delete-race'\n"
        );
        assert_eq!(
            journal.current().await.unwrap().unwrap().terminal,
            Some(OperationTerminalState::NeedsAttention)
        );
    }

    #[tokio::test]
    async fn p1_restore_crash_after_key_delete_restores_backup_before_reporting_drift() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let journal = FileOperationJournal::new(root.path().join("journal"));
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let config_path = codex_home.join("config.toml");
        std::fs::write(&config_path, "external='after-delete-crash'\n").unwrap();
        let filesystem = NativeConfigFilesystem::new(codex_home, data);
        let credentials = VersionedCredentials::default();
        credentials
            .put(&SecretKey::new(b"secret".to_vec()).unwrap())
            .await
            .unwrap();
        let operation_id = Uuid::new_v4();
        assert!(credentials.prepare_replacement(operation_id).await.unwrap());
        credentials.delete().await.unwrap();
        journal
            .save(&OperationRecord {
                operation_id,
                operation_kind: OperationKind::Restore,
                updated_at_epoch_ms: 1_786_600_000_000,
                phase: OperationPhase::ApplyAndVerify,
                terminal: None,
                snapshot_sha256: Some("source".into()),
                rollback_snapshot_sha256: Some("rollback".into()),
                previous_committed_operation_id: Some(Uuid::new_v4()),
                credential_existed_before: Some(true),
                credential_backup_pending: true,
                credential_operation_state: CredentialOperationState::Prepared,
                config_write_state: ConfigWriteState::Applied,
                config_resource_state: ResourceWriteState::Applied,
                models_resource_state: ResourceWriteState::NotStarted,
                config_before_sha256: Some("before".into()),
                models_before_sha256: None,
                config_after_sha256: Some("expected-after".into()),
                models_after_sha256: None,
                restore_source_operation_id: Some(Uuid::new_v4()),
                restore_mode: Some(RestoreMode::Direct),
                restore_external_change_confirmed: false,
                restore_selected_fields: vec!["model".into()],
                restore_key_delete_requested: true,
                restore_key_deleted: false,
                written: Some(ManagedConfigValues::empty()),
                diagnostic_id: None,
            })
            .await
            .unwrap();

        let error = RecoverDeepSeek::new(
            credentials.clone(),
            ConfigTransaction::new(filesystem),
            journal.clone(),
        )
        .execute()
        .await
        .unwrap_err();

        assert_eq!(error.config_impact, ConfigImpact::NeedsAttention);
        assert_eq!(credentials.current().as_deref(), Some(b"secret".as_slice()));
        let record = journal.current().await.unwrap().unwrap();
        assert_eq!(
            record.terminal,
            Some(OperationTerminalState::NeedsAttention)
        );
        assert!(!record.credential_backup_pending);
    }
}
