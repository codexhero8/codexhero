#![forbid(unsafe_code)]

mod sha256;

use codexhero_core::{
    ConfigImpact, ConfigTransaction, ConnectAction, ConnectDeepSeek, DeepSeekModel,
    DeepSeekResponsesValidator, ErrorCode, FileOperationJournal, NativeCodexEnvironment,
    NativeConfigFilesystem, OperationPhase, OperationTerminalState, RecoverDeepSeek, RedactedError,
    RestoreChangeCategory, RestoreDeepSeek, RestoreMode, SecretKey, SystemCredentialStore,
    ports::{CodexEnvironment, OperationJournalStore, SecureCredentialStore},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Listener, Manager, Runtime, State};
use tokio::sync::Mutex;
use zeroize::Zeroize;

const PROGRESS_EVENT: &str = "deepseek://operation-progress";
const EXIT_EVENT: &str = "codexhero://request-exit";
#[cfg(windows)]
const HELPER_SHA256: &str = env!("CODEXHERO_HELPER_SHA256");
const LOCK_FILE_NAME: &str = "deepseek-operation.lock";

struct AppState {
    operation_lock: Mutex<()>,
    #[cfg(test)]
    test_backend: Option<TestBackend>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            operation_lock: Mutex::new(()),
            #[cfg(test)]
            test_backend: None,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DeepSeekState {
    status: &'static str,
    codex_installed: bool,
    codex_version: Option<String>,
    codex_detection_status: &'static str,
    key_saved: bool,
    baseline_available: bool,
    config_status: &'static str,
    last_verified_at: Option<u64>,
    current_provider: Option<String>,
    current_model: Option<String>,
    restart_required: bool,
    incomplete_operation: bool,
    error: Option<CommandError>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProgressEvent {
    operation_id: String,
    stage: &'static str,
    status: &'static str,
    message: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ConnectResult {
    operation_id: String,
    terminal_state: OperationTerminalState,
    configuration_changed: bool,
    restart_required: bool,
    evidence: ConnectEvidence,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConnectDeepSeekRequest {
    action: ConnectAction,
    model: DeepSeekModel,
    api_key: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ConnectEvidence {
    environment_protected: bool,
    api_key_validated: bool,
    configuration_verified: bool,
    credential_helper_verified: bool,
    codex_opened: bool,
    codex_spawned: bool,
    codex_auth_use_verified: bool,
    provider: String,
    model: String,
    verification_method: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RestorePreviewResult {
    can_restore: bool,
    mode: RestoreMode,
    requires_confirmation: bool,
    configuration_protected: bool,
    change_categories: Vec<RestoreChangeCategory>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RestoreResult {
    terminal_state: OperationTerminalState,
    mode: RestoreMode,
    configuration_verified: bool,
    key_deleted: bool,
    external_changes_overwritten: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CommandError {
    code: ErrorCode,
    message: String,
    configuration_changed: bool,
    configuration_impact: ConfigImpact,
    recommended_action: &'static str,
    diagnostic_id: String,
    details: String,
}

impl From<RedactedError> for CommandError {
    fn from(error: RedactedError) -> Self {
        let recommended_action = match error.code {
            ErrorCode::InvalidApiKey => "retry_key",
            ErrorCode::CodexLaunchFailed => "open_codex",
            ErrorCode::ExternalConflict => "restore",
            ErrorCode::NeedsAttention | ErrorCode::SnapshotCorrupt | ErrorCode::RollbackFailed => {
                "view_diagnostics"
            }
            _ => "retry",
        };
        let configuration_changed = error.config_impact == ConfigImpact::NeedsAttention;
        Self {
            code: error.code,
            message: error.message,
            configuration_changed,
            configuration_impact: error.config_impact,
            recommended_action,
            diagnostic_id: error.diagnostic_id.to_string(),
            details: format!("{:?} · 敏感内容已隐藏", error.code),
        }
    }
}

#[derive(Clone)]
struct RuntimePaths {
    app_data: PathBuf,
    codex_home: PathBuf,
}

impl RuntimePaths {
    fn resolve<R: Runtime>(app: &AppHandle<R>) -> Result<Self, CommandError> {
        let app_data = app.path().app_data_dir().map_err(|_| {
            CommandError::from(RedactedError::new(
                ErrorCode::PermissionDenied,
                ConfigImpact::Unchanged,
                "无法访问 codexhero 数据目录。",
                "请检查当前用户目录权限后重试。",
            ))
        })?;
        let codex_home = app
            .path()
            .home_dir()
            .map_err(|_| {
                CommandError::from(RedactedError::unchanged(ErrorCode::CodexNotInstalled))
            })?
            .join(".codex");
        Ok(Self {
            app_data,
            codex_home,
        })
    }

    fn config(&self) -> ConfigTransaction {
        ConfigTransaction::new(NativeConfigFilesystem::new(
            self.codex_home.clone(),
            self.app_data.join("deepseek"),
        ))
    }

    fn journal(&self) -> FileOperationJournal {
        FileOperationJournal::new(self.app_data.join("operations"))
    }

    fn helper_target(&self) -> PathBuf {
        let expected = packaged_helper_sha256().unwrap_or_else(|| "UNAVAILABLE".to_string());
        immutable_helper_path(&self.app_data, &expected)
    }

    fn operation_lock(&self) -> PathBuf {
        self.app_data.join(LOCK_FILE_NAME)
    }
}

#[derive(Debug)]
struct ProcessOperationLock {
    path: PathBuf,
    owner: String,
}

impl ProcessOperationLock {
    fn acquire(path: PathBuf) -> Result<Self, RedactedError> {
        let parent = path
            .parent()
            .ok_or_else(|| operation_lock_error(ErrorCode::NeedsAttention))?;
        fs::create_dir_all(parent).map_err(|_| operation_lock_error(ErrorCode::NeedsAttention))?;
        reject_lock_link_or_reparse(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(parent, fs::Permissions::from_mode(0o700))
                .map_err(|_| operation_lock_error(ErrorCode::NeedsAttention))?;
        }
        let owner = lock_owner();
        for _ in 0..2 {
            let opened = {
                let mut options = OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                }
                options.open(&path)
            };
            match opened {
                Ok(mut file) => {
                    if file
                        .write_all(owner.as_bytes())
                        .and_then(|_| file.sync_all())
                        .is_err()
                    {
                        let _ = fs::remove_file(&path);
                        return Err(operation_lock_error(ErrorCode::NeedsAttention));
                    }
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
                            .map_err(|_| operation_lock_error(ErrorCode::NeedsAttention))?;
                    }
                    return Ok(Self { path, owner });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    reject_lock_link_or_reparse(&path)?;
                    let observed = fs::read_to_string(&path)
                        .map_err(|_| operation_lock_error(ErrorCode::NeedsAttention))?;
                    let pid = parse_lock_pid(&observed)
                        .ok_or_else(|| operation_lock_error(ErrorCode::NeedsAttention))?;
                    match pid_liveness(pid) {
                        PidLiveness::Alive => {
                            return Err(operation_lock_error(ErrorCode::OperationInProgress));
                        }
                        PidLiveness::Unknown => {
                            return Err(operation_lock_error(ErrorCode::NeedsAttention));
                        }
                        PidLiveness::Dead => {
                            let current = fs::read_to_string(&path)
                                .map_err(|_| operation_lock_error(ErrorCode::NeedsAttention))?;
                            if current != observed {
                                return Err(operation_lock_error(ErrorCode::OperationInProgress));
                            }
                            fs::remove_file(&path)
                                .map_err(|_| operation_lock_error(ErrorCode::NeedsAttention))?;
                        }
                    }
                }
                Err(_) => return Err(operation_lock_error(ErrorCode::NeedsAttention)),
            }
        }
        Err(operation_lock_error(ErrorCode::OperationInProgress))
    }
}

fn reject_lock_link_or_reparse(path: &Path) -> Result<(), RedactedError> {
    let metadata =
        fs::symlink_metadata(path).map_err(|_| operation_lock_error(ErrorCode::NeedsAttention))?;
    #[cfg(unix)]
    if metadata.file_type().is_symlink() {
        return Err(operation_lock_error(ErrorCode::NeedsAttention));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(operation_lock_error(ErrorCode::NeedsAttention));
        }
    }
    Ok(())
}

impl Drop for ProcessOperationLock {
    fn drop(&mut self) {
        if fs::read_to_string(&self.path).is_ok_and(|current| current == self.owner) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PidLiveness {
    Alive,
    Dead,
    Unknown,
}

fn lock_owner() -> String {
    let created = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    format!(
        "pid={}\ncreated_ms={}\nnonce={}\n",
        std::process::id(),
        created,
        uuid::Uuid::new_v4()
    )
}

fn parse_lock_pid(owner: &str) -> Option<u32> {
    owner
        .lines()
        .find_map(|line| line.strip_prefix("pid=")?.parse().ok())
}

fn pid_liveness(pid: u32) -> PidLiveness {
    if pid == std::process::id() {
        return PidLiveness::Alive;
    }
    #[cfg(unix)]
    {
        match std::process::Command::new("/bin/kill")
            .args(["-0", &pid.to_string()])
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .output()
        {
            Ok(output) if output.status.success() => PidLiveness::Alive,
            Ok(output) if String::from_utf8_lossy(&output.stderr).contains("No such process") => {
                PidLiveness::Dead
            }
            Ok(_) => PidLiveness::Unknown,
            Err(_) => PidLiveness::Unknown,
        }
    }
    #[cfg(windows)]
    {
        match std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .stdin(Stdio::null())
            .output()
        {
            Ok(output) if output.status.success() => {
                let text = String::from_utf8_lossy(&output.stdout);
                if text.contains(&format!("\"{pid}\"")) {
                    PidLiveness::Alive
                } else {
                    PidLiveness::Dead
                }
            }
            _ => PidLiveness::Unknown,
        }
    }
    #[cfg(not(any(unix, windows)))]
    PidLiveness::Unknown
}

fn operation_lock_error(code: ErrorCode) -> RedactedError {
    match code {
        ErrorCode::OperationInProgress => RedactedError::unchanged(code),
        _ => RedactedError::new(
            ErrorCode::NeedsAttention,
            ConfigImpact::NeedsAttention,
            "无法安全确认配置操作锁的归属。",
            "请停止自动操作并查看脱敏诊断。",
        ),
    }
}

#[tauri::command]
async fn get_deepseek_state<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
) -> Result<DeepSeekState, CommandError> {
    #[cfg(test)]
    if let Some(backend) = &state.test_backend {
        return test_get_deepseek_state(backend).await;
    }
    let paths = RuntimePaths::resolve(&app)?;
    let recovery_guard = state.operation_lock.try_lock();
    let local_operation_active = recovery_guard.is_err();
    let mut external_operation_active = false;
    let mut process_lock_error = None;
    let process_guard = if recovery_guard.is_ok() {
        match ProcessOperationLock::acquire(paths.operation_lock()) {
            Ok(guard) => Some(guard),
            Err(error) if error.code == ErrorCode::OperationInProgress => {
                external_operation_active = true;
                None
            }
            Err(error) => {
                process_lock_error = Some(error);
                None
            }
        }
    } else {
        None
    };
    let operation_active = local_operation_active || external_operation_active;
    let recovery_error = if process_guard.is_some() {
        RecoverDeepSeek::new(
            SystemCredentialStore::with_trusted_helper(paths.helper_target()),
            paths.config(),
            paths.journal(),
        )
        .execute()
        .await
        .err()
    } else {
        process_lock_error
    };
    let environment = NativeCodexEnvironment::new(paths.codex_home.clone());
    let installation = environment.detect().await;
    let credential = SystemCredentialStore::default();
    let key_saved = credential.exists().await.map_err(CommandError::from)?;
    let record = paths
        .journal()
        .current()
        .await
        .map_err(CommandError::from)?;
    let incomplete_operation = record.as_ref().is_some_and(|item| item.terminal.is_none());
    let baseline_claimed = record.as_ref().is_some_and(|item| {
        item.terminal == Some(OperationTerminalState::Committed) && item.snapshot_sha256.is_some()
    });
    let snapshot_error = if baseline_claimed && recovery_error.is_none() && !operation_active {
        RestoreDeepSeek::new(
            SystemCredentialStore::with_trusted_helper(paths.helper_target()),
            paths.config(),
            paths.journal(),
        )
        .preview()
        .await
        .err()
    } else {
        None
    };
    let baseline_available = baseline_claimed && snapshot_error.is_none();
    let needs_attention = recovery_error.is_some()
        || snapshot_error.is_some()
        || record
            .as_ref()
            .is_some_and(|item| item.terminal == Some(OperationTerminalState::NeedsAttention));
    let helper_path = paths.helper_target();
    let helper_verified = packaged_helper_sha256()
        .ok_or_else(|| RedactedError::unchanged(ErrorCode::SecureStoreUnavailable))
        .and_then(|expected| verify_helper_binary(&helper_path, &expected));
    let config = paths.config();
    let verified = if helper_verified.is_ok() {
        match config.current_deepseek_model() {
            Ok(Some(model)) => config.verify_for_model(&helper_path, model),
            Ok(None) => Err(RedactedError::unchanged(ErrorCode::ConfigSyntax)),
            Err(error) => Err(error),
        }
    } else {
        Err(helper_verified
            .clone()
            .expect_err("failed helper validation must retain its redacted error"))
    };
    let helper_needs_attention = baseline_claimed && key_saved && helper_verified.is_err();
    let connected = connection_is_verified(
        baseline_available,
        key_saved,
        verified.is_ok(),
        helper_verified.is_ok(),
    );
    let current = verified.ok();
    let current_provider = current
        .as_ref()
        .and_then(|values| value_without_quotes(values.fields.get("model_provider")?));
    let current_model = current
        .as_ref()
        .and_then(|values| value_without_quotes(values.fields.get("model")?));
    let (codex_installed, codex_version, codex_detection_status) = match &installation {
        Ok(item) => (true, Some(item.version.to_string()), "ready"),
        Err(error) if error.code == ErrorCode::CodexVersionTooOld => {
            (false, None, "version_too_old")
        }
        Err(_) => (false, None, "not_found"),
    };
    Ok(DeepSeekState {
        status: if operation_active {
            "connecting"
        } else if needs_attention || helper_needs_attention || incomplete_operation {
            "needs_attention"
        } else if connected {
            "connected"
        } else {
            "not_connected"
        },
        codex_installed,
        codex_version,
        codex_detection_status,
        key_saved,
        baseline_available,
        config_status: if connected {
            "normal"
        } else if baseline_available {
            "drifted"
        } else {
            "unknown"
        },
        last_verified_at: record
            .as_ref()
            .filter(|item| item.terminal == Some(OperationTerminalState::Committed))
            .map(|item| item.updated_at_epoch_ms),
        current_provider,
        current_model,
        restart_required: connected
            && installation
                .as_ref()
                .is_ok_and(|installation| installation.running),
        incomplete_operation,
        error: recovery_error
            .or(snapshot_error)
            .or_else(|| {
                (baseline_claimed && key_saved && !operation_active)
                    .then(|| helper_verified.err())
                    .flatten()
            })
            .map(CommandError::from)
            .or_else(|| {
                (needs_attention
                    || helper_needs_attention
                    || (incomplete_operation && !operation_active))
                    .then(|| {
                        Some(CommandError::from(RedactedError::new(
                            ErrorCode::NeedsAttention,
                            ConfigImpact::NeedsAttention,
                            "检测到未完成或需要确认的配置操作。",
                            "请先查看安全处理建议。",
                        )))
                    })
                    .flatten()
            }),
    })
}

fn connection_is_verified(
    baseline_available: bool,
    key_saved: bool,
    config_verified: bool,
    helper_verified: bool,
) -> bool {
    baseline_available && key_saved && config_verified && helper_verified
}

#[tauri::command]
async fn connect_deepseek<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    mut request: ConnectDeepSeekRequest,
) -> Result<ConnectResult, CommandError> {
    let _guard = state.operation_lock.try_lock().map_err(|_| {
        CommandError::from(RedactedError::unchanged(ErrorCode::OperationInProgress))
    })?;
    #[cfg(test)]
    if let Some(backend) = &state.test_backend {
        return test_connect_deepseek(&app, backend, request).await;
    }
    let paths = RuntimePaths::resolve(&app)?;
    let _process_guard =
        ProcessOperationLock::acquire(paths.operation_lock()).map_err(CommandError::from)?;
    let helper_path = install_helper(&paths).map_err(CommandError::from)?;
    let service = ConnectDeepSeek::new(
        NativeCodexEnvironment::new(paths.codex_home.clone()),
        DeepSeekResponsesValidator::new().map_err(CommandError::from)?,
        SystemCredentialStore::with_trusted_helper(helper_path.clone()),
        paths.config(),
        paths.journal(),
    );
    let event_app = app.clone();
    let progress = Arc::new(
        move |operation_id: uuid::Uuid, phase: OperationPhase, raw_status: &'static str| {
            let status = match raw_status {
                "started" => "active",
                "completed" => "completed",
                "failed" => "failed",
                _ => "pending",
            };
            let message = match (phase, raw_status) {
                (_, "failed") => "此步骤未完成，已停止继续写入。",
                (_, "completed") => "此步骤已完成。",
                (OperationPhase::DetectEnvironment, _) => "正在检查系统与 Codex 环境。",
                (OperationPhase::ProtectConfiguration, _) => "正在创建可验证的配置快照。",
                (OperationPhase::ValidateApiKey, _) => "正在验证 DeepSeek API Key。",
                (OperationPhase::ApplyAndVerify, _) => "正在安全写入并重新读取配置。",
                (OperationPhase::OpenCodex, _) => {
                    "正在启动 Codex；真实模型请求需要在 Codex 中确认。"
                }
                (OperationPhase::ProtectCurrentConfiguration, _) => "正在保护当前配置。",
                (OperationPhase::RestoreOriginalConfiguration, _) => "正在恢复接入前配置。",
                (OperationPhase::VerifyRestore, _) => "正在重新读取并验证恢复结果。",
                (OperationPhase::RemoveDeepSeekCredential, _) => {
                    "正在从安全存储中移除 DeepSeek API Key。"
                }
            };
            let _ = event_app.emit(
                PROGRESS_EVENT,
                ProgressEvent {
                    operation_id: operation_id.to_string(),
                    stage: phase_name(phase),
                    status,
                    message,
                },
            );
        },
    );
    let key = request
        .api_key
        .take()
        .map(|mut api_key| {
            let key_bytes = api_key.trim().as_bytes().to_vec();
            api_key.zeroize();
            SecretKey::new(key_bytes)
        })
        .transpose()
        .map_err(CommandError::from)?;
    let outcome = service
        .execute_action(request.action, request.model, key, &helper_path, progress)
        .await
        .map_err(CommandError::from)?;
    Ok(ConnectResult {
        operation_id: outcome.operation_id.to_string(),
        terminal_state: outcome.terminal,
        configuration_changed: true,
        restart_required: outcome.restart_required,
        evidence: ConnectEvidence {
            environment_protected: true,
            api_key_validated: true,
            configuration_verified: true,
            credential_helper_verified: outcome.credential_helper_verified,
            codex_opened: false,
            codex_spawned: outcome.codex_spawned,
            codex_auth_use_verified: false,
            provider: outcome.codex_evidence.provider,
            model: outcome.codex_evidence.model,
            verification_method: outcome.codex_evidence.method,
        },
    })
}

#[tauri::command]
async fn open_codex<R: Runtime>(
    app: AppHandle<R>,
    _state: State<'_, AppState>,
) -> Result<(), CommandError> {
    #[cfg(test)]
    if let Some(backend) = &_state.test_backend {
        return backend
            .environment()
            .launch(&backend.codex_executable)
            .await
            .map_err(CommandError::from);
    }
    let paths = RuntimePaths::resolve(&app)?;
    let environment = NativeCodexEnvironment::new(paths.codex_home);
    let installation = environment.detect().await.map_err(CommandError::from)?;
    environment
        .launch(&installation.executable)
        .await
        .map_err(CommandError::from)
}

#[tauri::command]
async fn preview_restore<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
) -> Result<RestorePreviewResult, CommandError> {
    let _guard = state.operation_lock.try_lock().map_err(|_| {
        CommandError::from(RedactedError::unchanged(ErrorCode::OperationInProgress))
    })?;
    #[cfg(test)]
    if let Some(backend) = &state.test_backend {
        return test_preview_restore(backend).await;
    }
    let paths = RuntimePaths::resolve(&app)?;
    let _process_guard =
        ProcessOperationLock::acquire(paths.operation_lock()).map_err(CommandError::from)?;
    let preview = RestoreDeepSeek::new(
        SystemCredentialStore::with_trusted_helper(paths.helper_target()),
        paths.config(),
        paths.journal(),
    )
    .preview()
    .await
    .map_err(CommandError::from)?;
    Ok(preview_result(preview))
}

#[tauri::command]
async fn restore_deepseek<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    confirm_external_change: bool,
) -> Result<RestoreResult, CommandError> {
    let _guard = state.operation_lock.try_lock().map_err(|_| {
        CommandError::from(RedactedError::unchanged(ErrorCode::OperationInProgress))
    })?;
    #[cfg(test)]
    if let Some(backend) = &state.test_backend {
        return test_restore_deepseek(backend, confirm_external_change).await;
    }
    let paths = RuntimePaths::resolve(&app)?;
    let _process_guard =
        ProcessOperationLock::acquire(paths.operation_lock()).map_err(CommandError::from)?;
    let event_app = app.clone();
    let progress = Arc::new(
        move |operation_id: uuid::Uuid, phase: OperationPhase, raw_status: &'static str| {
            let (status, message) = match raw_status {
                "started" => ("active", restore_phase_message(phase)),
                "completed" => ("completed", "此步骤已完成。"),
                "failed" => ("failed", "此步骤未完成，已停止继续恢复。"),
                _ => ("pending", restore_phase_message(phase)),
            };
            let _ = event_app.emit(
                PROGRESS_EVENT,
                ProgressEvent {
                    operation_id: operation_id.to_string(),
                    stage: phase_name(phase),
                    status,
                    message,
                },
            );
        },
    );
    let outcome = RestoreDeepSeek::new(
        SystemCredentialStore::with_trusted_helper(paths.helper_target()),
        paths.config(),
        paths.journal(),
    )
    .execute(confirm_external_change, progress)
    .await
    .map_err(CommandError::from)?;
    Ok(RestoreResult {
        terminal_state: OperationTerminalState::RolledBack,
        mode: outcome.preview.mode,
        configuration_verified: outcome.configuration_verified,
        key_deleted: outcome.key_deleted,
        external_changes_overwritten: outcome.external_changes_overwritten,
    })
}

fn preview_result(preview: codexhero_core::RestorePreview) -> RestorePreviewResult {
    RestorePreviewResult {
        can_restore: preview.snapshot_valid,
        mode: preview.mode,
        requires_confirmation: preview.requires_confirmation,
        configuration_protected: preview.configuration_protected,
        change_categories: preview.change_categories,
    }
}

fn phase_name(phase: OperationPhase) -> &'static str {
    match phase {
        OperationPhase::DetectEnvironment => "detect_environment",
        OperationPhase::ProtectConfiguration => "protect_configuration",
        OperationPhase::ValidateApiKey => "validate_api_key",
        OperationPhase::ApplyAndVerify => "apply_and_verify",
        OperationPhase::OpenCodex => "open_codex",
        OperationPhase::ProtectCurrentConfiguration => "protect_current_configuration",
        OperationPhase::RestoreOriginalConfiguration => "restore_original_configuration",
        OperationPhase::VerifyRestore => "verify_restore",
        OperationPhase::RemoveDeepSeekCredential => "remove_deepseek_credential",
    }
}

fn value_without_quotes(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(|item| item.trim_matches('"').to_string())
}

fn restore_phase_message(phase: OperationPhase) -> &'static str {
    match phase {
        OperationPhase::ProtectCurrentConfiguration => "正在保护当前配置。",
        OperationPhase::RestoreOriginalConfiguration => "正在恢复接入前配置。",
        OperationPhase::VerifyRestore => "正在重新读取并验证恢复结果。",
        OperationPhase::RemoveDeepSeekCredential => "正在从安全存储中移除 DeepSeek API Key。",
        _ => "正在安全处理恢复操作。",
    }
}

fn install_helper(paths: &RuntimePaths) -> Result<PathBuf, RedactedError> {
    let source = helper_source().ok_or_else(|| {
        RedactedError::new(
            ErrorCode::SecureStoreUnavailable,
            ConfigImpact::Unchanged,
            "安装包中缺少凭据 helper。",
            "请重新安装 codexhero。",
        )
    })?;
    let expected_sha256 = expected_helper_sha256(&source)?;
    let target = immutable_helper_path(&paths.app_data, &expected_sha256);
    let parent = target
        .parent()
        .ok_or_else(|| RedactedError::unchanged(ErrorCode::PermissionDenied))?;
    reject_helper_path_links_or_reparse(parent)?;
    fs::create_dir_all(parent).map_err(|_| {
        RedactedError::new(
            ErrorCode::PermissionDenied,
            ConfigImpact::Unchanged,
            "无法部署凭据 helper。",
            "请检查 codexhero 数据目录权限后重试。",
        )
    })?;
    reject_helper_path_links_or_reparse(parent)?;
    #[cfg(windows)]
    let parent_identity = WindowsDirectoryIdentity::capture(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700))
            .map_err(|_| RedactedError::unchanged(ErrorCode::PermissionDenied))?;
    }
    verify_helper_binary(&source, &expected_sha256)?;
    #[cfg(windows)]
    parent_identity.verify(parent)?;
    match fs::symlink_metadata(&target) {
        Ok(_) => {
            verify_helper_binary(&target, &expected_sha256)?;
            #[cfg(windows)]
            parent_identity.verify(parent)?;
            return Ok(target);
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(RedactedError::unchanged(ErrorCode::SecureStoreUnavailable)),
    }
    let temporary = helper_candidate(&target);
    #[cfg(windows)]
    copy_helper_exclusive(&source, &temporary, Some(&parent_identity))?;
    #[cfg(not(windows))]
    copy_helper_exclusive(&source, &temporary)?;
    if let Err(error) = verify_helper_binary(&temporary, &expected_sha256) {
        if fs::remove_file(&temporary).is_err() {
            return Err(RedactedError::new(
                ErrorCode::NeedsAttention,
                ConfigImpact::NeedsAttention,
                "凭据 helper 候选校验失败且无法安全清理。",
                "请停止自动操作并查看脱敏诊断。",
            ));
        }
        return Err(error);
    }
    #[cfg(windows)]
    parent_identity.verify(parent)?;
    let linked = fs::hard_link(&temporary, &target);
    #[cfg(windows)]
    if parent_identity.verify(parent).is_err() {
        return Err(RedactedError::new(
            ErrorCode::NeedsAttention,
            ConfigImpact::NeedsAttention,
            "凭据 helper 部署期间目录身份发生变化。",
            "请停止自动操作并查看脱敏诊断。",
        ));
    }
    match linked {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            verify_helper_binary(&target, &expected_sha256)?;
        }
        Err(_) => {
            fs::remove_file(&temporary).map_err(|_| {
                RedactedError::new(
                    ErrorCode::NeedsAttention,
                    ConfigImpact::NeedsAttention,
                    "凭据 helper 安装失败且无法清理候选文件。",
                    "请停止自动操作并查看脱敏诊断。",
                )
            })?;
            return Err(RedactedError::unchanged(ErrorCode::PermissionDenied));
        }
    }
    fs::remove_file(&temporary).map_err(|_| {
        RedactedError::new(
            ErrorCode::NeedsAttention,
            ConfigImpact::NeedsAttention,
            "凭据 helper 已安装但候选文件无法清理。",
            "请停止自动操作并查看脱敏诊断。",
        )
    })?;
    verify_helper_binary(&target, &expected_sha256)?;
    #[cfg(windows)]
    parent_identity.verify(parent)?;
    Ok(target)
}

fn helper_path_error() -> RedactedError {
    RedactedError::new(
        ErrorCode::SecureStoreUnavailable,
        ConfigImpact::Unchanged,
        "凭据 helper 路径不安全。",
        "请重新安装 codexhero。",
    )
}

fn reject_helper_path_links_or_reparse(path: &Path) -> Result<(), RedactedError> {
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component.as_os_str());
        let metadata = match fs::symlink_metadata(&current) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Err(helper_path_error()),
        };
        if metadata.file_type().is_symlink() {
            return Err(helper_path_error());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
            if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(helper_path_error());
            }
        }
    }
    Ok(())
}

fn read_helper_bytes(helper: &Path) -> Result<Vec<u8>, RedactedError> {
    reject_helper_path_links_or_reparse(helper)?;
    #[cfg(windows)]
    {
        use std::io::Read;
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(helper)
            .map_err(|_| RedactedError::unchanged(ErrorCode::SecureStoreUnavailable))?;
        let metadata = file
            .metadata()
            .map_err(|_| RedactedError::unchanged(ErrorCode::SecureStoreUnavailable))?;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || !metadata.is_file() {
            return Err(helper_path_error());
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|_| RedactedError::unchanged(ErrorCode::SecureStoreUnavailable))?;
        Ok(bytes)
    }
    #[cfg(not(windows))]
    {
        fs::read(helper).map_err(|_| RedactedError::unchanged(ErrorCode::SecureStoreUnavailable))
    }
}

#[cfg(windows)]
#[derive(Debug)]
struct WindowsDirectoryIdentity {
    handle: same_file::Handle,
}

#[cfg(windows)]
impl WindowsDirectoryIdentity {
    fn capture(path: &Path) -> Result<Self, RedactedError> {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        const FILE_SHARE_READ: u32 = 0x0000_0001;
        const FILE_SHARE_WRITE: u32 = 0x0000_0002;

        reject_helper_path_links_or_reparse(path)?;
        let directory = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .map_err(|_| helper_path_error())?;
        let metadata = directory.metadata().map_err(|_| helper_path_error())?;
        if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(helper_path_error());
        }
        let handle = same_file::Handle::from_file(directory).map_err(|_| helper_path_error())?;
        Ok(Self { handle })
    }

    fn verify(&self, path: &Path) -> Result<(), RedactedError> {
        let observed = Self::capture(path)?;
        if self.handle != observed.handle {
            return Err(helper_path_error());
        }
        Ok(())
    }
}

#[cfg(windows)]
fn copy_helper_exclusive(
    source: &Path,
    target: &Path,
    parent_identity: Option<&WindowsDirectoryIdentity>,
) -> Result<(), RedactedError> {
    copy_helper_exclusive_impl(source, target, parent_identity)
}

#[cfg(not(windows))]
fn copy_helper_exclusive(source: &Path, target: &Path) -> Result<(), RedactedError> {
    copy_helper_exclusive_impl(source, target)
}

#[cfg(windows)]
fn copy_helper_exclusive_impl(
    source: &Path,
    target: &Path,
    parent_identity: Option<&WindowsDirectoryIdentity>,
) -> Result<(), RedactedError> {
    if let Some(identity) = parent_identity {
        identity.verify(target.parent().ok_or_else(helper_path_error)?)?;
    }
    copy_helper_exclusive_body(source, target, parent_identity)
}

#[cfg(not(windows))]
fn copy_helper_exclusive_impl(source: &Path, target: &Path) -> Result<(), RedactedError> {
    copy_helper_exclusive_body(source, target)
}

#[cfg(windows)]
fn copy_helper_exclusive_body(
    source: &Path,
    target: &Path,
    parent_identity: Option<&WindowsDirectoryIdentity>,
) -> Result<(), RedactedError> {
    let bytes = read_helper_bytes(source)?;
    let parent = target.parent().ok_or_else(helper_path_error)?;
    reject_helper_path_links_or_reparse(parent)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o700);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let mut file = options.open(target).map_err(|_| {
        RedactedError::new(
            ErrorCode::PermissionDenied,
            ConfigImpact::Unchanged,
            "无法部署凭据 helper。",
            "请检查 codexhero 数据目录权限后重试。",
        )
    })?;
    if let Some(identity) = parent_identity {
        identity.verify(parent).map_err(|_| {
            RedactedError::new(
                ErrorCode::NeedsAttention,
                ConfigImpact::NeedsAttention,
                "凭据 helper 候选创建期间目录身份发生变化。",
                "请停止自动操作并查看脱敏诊断。",
            )
        })?;
    }
    reject_helper_path_links_or_reparse(target)?;
    file.write_all(&bytes)
        .and_then(|_| file.sync_all())
        .map_err(|_| RedactedError::unchanged(ErrorCode::PermissionDenied))
}

#[cfg(not(windows))]
fn copy_helper_exclusive_body(source: &Path, target: &Path) -> Result<(), RedactedError> {
    let bytes = read_helper_bytes(source)?;
    let parent = target.parent().ok_or_else(helper_path_error)?;
    reject_helper_path_links_or_reparse(parent)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o700);
    }
    let mut file = options.open(target).map_err(|_| {
        RedactedError::new(
            ErrorCode::PermissionDenied,
            ConfigImpact::Unchanged,
            "无法部署凭据 helper。",
            "请检查 codexhero 数据目录权限后重试。",
        )
    })?;
    reject_helper_path_links_or_reparse(target)?;
    file.write_all(&bytes)
        .and_then(|_| file.sync_all())
        .map_err(|_| RedactedError::unchanged(ErrorCode::PermissionDenied))
}

fn packaged_helper_sha256() -> Option<String> {
    let source = helper_source()?;
    expected_helper_sha256(&source).ok()
}

fn expected_helper_sha256(_source: &Path) -> Result<String, RedactedError> {
    #[cfg(windows)]
    {
        if HELPER_SHA256 == "UNAVAILABLE" {
            return Err(RedactedError::unchanged(ErrorCode::SecureStoreUnavailable));
        }
        Ok(HELPER_SHA256.to_string())
    }
    #[cfg(not(windows))]
    {
        let bytes = fs::read(_source)
            .map_err(|_| RedactedError::unchanged(ErrorCode::SecureStoreUnavailable))?;
        Ok(sha256::digest_hex(&bytes))
    }
}

fn immutable_helper_path(app_data: &Path, sha256: &str) -> PathBuf {
    let content_hash = if sha256.len() == 64
        && sha256
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        sha256
    } else {
        "invalid-hash"
    };
    let file = if cfg!(windows) {
        format!("codexhero-auth-helper-{content_hash}.exe")
    } else {
        format!("codexhero-auth-helper-{content_hash}")
    };
    app_data.join("bin").join(file)
}

fn helper_candidate(target: &Path) -> PathBuf {
    let nonce = uuid::Uuid::new_v4();
    if cfg!(windows) {
        target.with_file_name(format!("codexhero-auth-helper.installing-{nonce}.exe"))
    } else {
        target.with_file_name(format!("codexhero-auth-helper.installing-{nonce}"))
    }
}

fn verify_helper_binary(helper: &Path, expected_sha256: &str) -> Result<(), RedactedError> {
    let bytes = read_helper_bytes(helper)?;
    if expected_sha256 == "UNAVAILABLE" || sha256::digest_hex(&bytes) != expected_sha256 {
        return Err(RedactedError::new(
            ErrorCode::SecureStoreUnavailable,
            ConfigImpact::Unchanged,
            "凭据 helper 完整性校验失败。",
            "请重新安装 codexhero。",
        ));
    }
    helper_self_test(helper)
}

fn helper_self_test(helper: &Path) -> Result<(), RedactedError> {
    let output = std::process::Command::new(helper)
        .arg("--codexhero-self-test")
        .output()
        .map_err(|_| RedactedError::unchanged(ErrorCode::SecureStoreUnavailable))?;
    if output.status.success()
        || !output.stdout.is_empty()
        || String::from_utf8_lossy(&output.stderr).trim() != "CH_AUTH_ARGS"
    {
        return Err(RedactedError::new(
            ErrorCode::SecureStoreUnavailable,
            ConfigImpact::Unchanged,
            "凭据 helper 自检失败。",
            "请重新安装 codexhero。",
        ));
    }
    Ok(())
}

fn helper_source() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let file_name = if cfg!(windows) {
        "codexhero-auth-helper.exe"
    } else {
        "codexhero-auth-helper"
    };
    let mut candidates = vec![executable.parent()?.join(file_name)];
    if let Some(parent) = executable.parent().and_then(Path::parent) {
        candidates.push(parent.join(file_name));
    }
    candidates.into_iter().find(|path| path.is_file())
}

pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .setup(|app| {
            let exit_handle = app.handle().clone();
            app.listen(EXIT_EVENT, move |_| {
                // codexhero is a single-window control plane. On macOS, merely
                // closing the WebView can leave the process alive, so the
                // visible close action explicitly exits the application.
                exit_handle.exit(0);
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_deepseek_state,
            connect_deepseek,
            open_codex,
            preview_restore,
            restore_deepseek
        ])
        .run(tauri::generate_context!())
        .expect("codexhero failed to start");
}

#[cfg(test)]
#[path = "../../../../tests/tauri/mock_runtime_backend_ipc.rs"]
mod mock_runtime_backend_ipc;
#[cfg(test)]
use mock_runtime_backend_ipc::{
    TestBackend, test_connect_deepseek, test_get_deepseek_state, test_preview_restore,
    test_restore_deepseek,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn test_directory(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("codexhero-tauri-{name}-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn process_lock_rejects_competing_owner_and_raii_releases() {
        let root = test_directory("process-lock");
        let path = root.join(LOCK_FILE_NAME);
        let first = ProcessOperationLock::acquire(path.clone()).expect("first lock");
        let competing = ProcessOperationLock::acquire(path.clone()).expect_err("must compete");
        assert_eq!(competing.code, ErrorCode::OperationInProgress);
        drop(first);
        let second = ProcessOperationLock::acquire(path.clone()).expect("released lock");
        drop(second);
        assert!(!path.exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn malformed_lock_is_conservatively_needs_attention() {
        let root = test_directory("malformed-lock");
        fs::create_dir_all(&root).unwrap();
        let path = root.join(LOCK_FILE_NAME);
        fs::write(&path, "not-owner-metadata").unwrap();
        let error = ProcessOperationLock::acquire(path).expect_err("must not steal unknown lock");
        assert_eq!(error.code, ErrorCode::NeedsAttention);
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_lock_is_rejected_without_touching_target() {
        use std::os::unix::fs::symlink;

        let root = test_directory("symlink-lock");
        fs::create_dir_all(&root).unwrap();
        let target = root.join("target");
        fs::write(&target, "pid=2147483647\ncreated_ms=1\nnonce=target\n").unwrap();
        let path = root.join(LOCK_FILE_NAME);
        symlink(&target, &path).unwrap();

        let error = ProcessOperationLock::acquire(path).expect_err("must reject symlink");
        assert_eq!(error.code, ErrorCode::NeedsAttention);
        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            "pid=2147483647\ncreated_ms=1\nnonce=target\n"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn dead_owner_lock_is_reclaimed_without_stealing_live_lock() {
        let root = test_directory("stale-lock");
        fs::create_dir_all(&root).unwrap();
        let path = root.join(LOCK_FILE_NAME);
        fs::write(&path, "pid=2147483647\ncreated_ms=1\nnonce=stale-test\n").unwrap();
        let reclaimed = ProcessOperationLock::acquire(path.clone()).expect("reclaim dead owner");
        assert_eq!(
            parse_lock_pid(&fs::read_to_string(&path).unwrap()),
            Some(std::process::id())
        );
        drop(reclaimed);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn helper_path_is_content_addressed_and_immutable() {
        let root = Path::new("/tmp/codexhero-helper-path-test");
        let first = immutable_helper_path(
            root,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        );
        let same = immutable_helper_path(
            root,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        );
        let other = immutable_helper_path(
            root,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        );
        assert_eq!(first, same);
        assert_ne!(first, other);
        assert!(
            first
                .to_string_lossy()
                .contains("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        );
    }

    #[test]
    fn connected_state_requires_current_helper_verification() {
        assert!(connection_is_verified(true, true, true, true));
        assert!(!connection_is_verified(true, true, true, false));
        assert!(!connection_is_verified(true, true, false, true));
    }

    #[test]
    fn rolled_back_error_reports_current_configuration_as_safe() {
        let error = RedactedError {
            config_impact: ConfigImpact::RolledBack,
            ..RedactedError::unchanged(ErrorCode::Unknown)
        };

        let command_error = CommandError::from(error);

        assert!(!command_error.configuration_changed);
        assert_eq!(command_error.configuration_impact, ConfigImpact::RolledBack);
    }

    #[test]
    fn helper_integrity_failure_is_rejected_before_execution() {
        let root = test_directory("helper-integrity");
        fs::create_dir_all(&root).unwrap();
        let helper = root.join("candidate-helper");
        fs::write(&helper, b"not the expected helper").unwrap();
        let error = verify_helper_binary(
            &helper,
            "0000000000000000000000000000000000000000000000000000000000000000",
        )
        .expect_err("hash mismatch must fail");
        assert_eq!(error.code, ErrorCode::SecureStoreUnavailable);
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn unsigned_helper_is_accepted_after_integrity_and_self_test_checks() {
        use std::os::unix::fs::PermissionsExt;

        let root = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!("unsigned-helper-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let helper = root.join("candidate-helper");
        let script = b"#!/bin/sh\necho CH_AUTH_ARGS >&2\nexit 2\n";
        fs::write(&helper, script).unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();

        verify_helper_binary(&helper, &sha256::digest_hex(script))
            .expect("an unsigned local helper should pass hash and self-test verification");

        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn helper_verification_rejects_symlinked_target() {
        use std::os::unix::fs::symlink;

        let root = test_directory("helper-symlink");
        fs::create_dir_all(&root).unwrap();
        let real = root.join("real-helper");
        let linked = root.join("linked-helper");
        fs::write(&real, b"helper bytes").unwrap();
        symlink(&real, &linked).unwrap();
        let error = verify_helper_binary(&linked, &sha256::digest_hex(b"helper bytes"))
            .expect_err("helper symlinks must fail closed");
        assert_eq!(error.code, ErrorCode::SecureStoreUnavailable);
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(windows)]
    #[test]
    fn windows_helper_path_rejects_junction_component() {
        let root = test_directory("helper-junction");
        let real = root.join("real");
        let junction = root.join("junction");
        fs::create_dir_all(&real).unwrap();
        fs::write(real.join("helper.exe"), b"helper bytes").unwrap();
        let status = std::process::Command::new("cmd.exe")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(&junction)
            .arg(&real)
            .status()
            .expect("mklink must be available on the Windows acceptance host");
        assert!(status.success(), "Windows junction fixture must be created");
        let error = reject_helper_path_links_or_reparse(&junction.join("helper.exe"))
            .expect_err("junction path must fail closed");
        assert_eq!(error.code, ErrorCode::SecureStoreUnavailable);
        fs::remove_dir(&junction).unwrap();
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(windows)]
    #[test]
    fn windows_parent_identity_detects_directory_replacement() {
        let root = test_directory("helper-parent-replacement");
        let parent = root.join("bin");
        let displaced = root.join("bin-original");
        fs::create_dir_all(&parent).unwrap();
        // The test handle deliberately permits replacement so the identity CAS
        // can be exercised. Production capture omits FILE_SHARE_DELETE and
        // therefore also blocks this replacement while the guard is alive.
        let identity = WindowsDirectoryIdentity {
            handle: same_file::Handle::from_path(&parent).unwrap(),
        };
        fs::rename(&parent, &displaced).unwrap();
        fs::create_dir(&parent).unwrap();

        let error = identity
            .verify(&parent)
            .expect_err("replacement directory must not match captured File ID");
        assert_eq!(error.code, ErrorCode::SecureStoreUnavailable);
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(windows)]
    #[test]
    fn windows_parent_identity_rejects_junction_swap() {
        let root = test_directory("helper-parent-junction-swap");
        let parent = root.join("bin");
        let displaced = root.join("bin-original");
        let redirect = root.join("redirect");
        fs::create_dir_all(&parent).unwrap();
        fs::create_dir_all(&redirect).unwrap();
        let identity = WindowsDirectoryIdentity {
            handle: same_file::Handle::from_path(&parent).unwrap(),
        };
        fs::rename(&parent, &displaced).unwrap();
        let status = std::process::Command::new("cmd.exe")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(&parent)
            .arg(&redirect)
            .status()
            .expect("mklink must be available on the Windows acceptance host");
        assert!(status.success(), "Windows junction fixture must be created");

        let error = identity
            .verify(&parent)
            .expect_err("junction replacement must fail closed");
        assert_eq!(error.code, ErrorCode::SecureStoreUnavailable);
        fs::remove_dir(&parent).unwrap();
        let _ = fs::remove_dir_all(root);
    }
}
