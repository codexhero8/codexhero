use super::*;
use async_trait::async_trait;
use codexhero_core::{
    CodexInstallation, CodexReadEvidence, DeepSeekResponsesValidator, SecretKey,
    ports::CredentialReplacementStatus,
};
use std::{
    collections::BTreeMap,
    process::Stdio,
    sync::{Arc, Mutex as StdMutex},
};

#[derive(Clone, Default)]
struct TestCredentialStore {
    inner: Arc<StdMutex<TestCredentialState>>,
}

#[derive(Default)]
struct TestCredentialState {
    active: Option<Vec<u8>>,
    replacements: BTreeMap<uuid::Uuid, Option<Vec<u8>>>,
}

#[async_trait]
impl SecureCredentialStore for TestCredentialStore {
    async fn put(&self, key: &SecretKey) -> Result<(), RedactedError> {
        self.inner.lock().unwrap().active = Some(key.expose().to_vec());
        Ok(())
    }

    async fn verify_helper_access(&self, expected: &SecretKey) -> Result<(), RedactedError> {
        if self.inner.lock().unwrap().active.as_deref() == Some(expected.expose()) {
            Ok(())
        } else {
            Err(RedactedError::unchanged(ErrorCode::SecureStoreUnavailable))
        }
    }

    async fn exists(&self) -> Result<bool, RedactedError> {
        Ok(self.inner.lock().unwrap().active.is_some())
    }

    async fn read_for_helper(&self) -> Result<SecretKey, RedactedError> {
        SecretKey::new(
            self.inner
                .lock()
                .unwrap()
                .active
                .clone()
                .ok_or_else(|| RedactedError::unchanged(ErrorCode::SecureStoreUnavailable))?,
        )
    }

    async fn delete(&self) -> Result<(), RedactedError> {
        self.inner.lock().unwrap().active = None;
        Ok(())
    }

    async fn prepare_replacement(&self, operation_id: uuid::Uuid) -> Result<bool, RedactedError> {
        let mut state = self.inner.lock().unwrap();
        let previous = state.active.clone();
        let existed = previous.is_some();
        state.replacements.insert(operation_id, previous);
        Ok(existed)
    }

    async fn rollback_replacement(&self, operation_id: uuid::Uuid) -> Result<(), RedactedError> {
        let mut state = self.inner.lock().unwrap();
        state.active = state
            .replacements
            .remove(&operation_id)
            .ok_or_else(|| RedactedError::unchanged(ErrorCode::SecureStoreUnavailable))?;
        Ok(())
    }

    async fn commit_replacement(&self, operation_id: uuid::Uuid) -> Result<(), RedactedError> {
        if self
            .inner
            .lock()
            .unwrap()
            .replacements
            .contains_key(&operation_id)
        {
            Ok(())
        } else {
            Err(RedactedError::unchanged(ErrorCode::SecureStoreUnavailable))
        }
    }

    async fn finalize_replacement(&self, operation_id: uuid::Uuid) -> Result<(), RedactedError> {
        self.inner
            .lock()
            .unwrap()
            .replacements
            .remove(&operation_id);
        Ok(())
    }

    async fn replacement_status(
        &self,
        operation_id: uuid::Uuid,
    ) -> Result<CredentialReplacementStatus, RedactedError> {
        Ok(
            if self
                .inner
                .lock()
                .unwrap()
                .replacements
                .contains_key(&operation_id)
            {
                CredentialReplacementStatus::Prepared
            } else {
                CredentialReplacementStatus::Missing
            },
        )
    }
}

#[derive(Clone)]
pub(super) struct TestCodexEnvironment {
    executable: PathBuf,
    codex_home: PathBuf,
}

#[async_trait]
impl CodexEnvironment for TestCodexEnvironment {
    async fn detect(&self) -> Result<CodexInstallation, RedactedError> {
        let output = tokio::process::Command::new(&self.executable)
            .arg("--version")
            .output()
            .await
            .map_err(|_| RedactedError::unchanged(ErrorCode::CodexNotInstalled))?;
        let version =
            NativeCodexEnvironment::parse_version(&String::from_utf8_lossy(&output.stdout))
                .ok_or_else(|| RedactedError::unchanged(ErrorCode::CodexVersionTooOld))?;
        Ok(CodexInstallation {
            executable: self.executable.clone(),
            version,
            running: false,
            codex_home: self.codex_home.clone(),
        })
    }

    async fn verify_loaded(&self, executable: &Path) -> Result<CodexReadEvidence, RedactedError> {
        let output = tokio::process::Command::new(executable)
            .args(["debug", "models"])
            .output()
            .await
            .map_err(|_| RedactedError::unchanged(ErrorCode::CodexLaunchFailed))?;
        let body = String::from_utf8_lossy(&output.stdout);
        if !output.status.success()
            || !body.contains("deepseek-v4-flash")
            || !body.contains("deepseek-v4-pro")
        {
            return Err(RedactedError::unchanged(ErrorCode::ModelUnavailable));
        }
        let config = fs::read_to_string(self.codex_home.join("config.toml"))
            .map_err(|_| RedactedError::unchanged(ErrorCode::ConfigSyntax))?;
        let model = if config.contains(DeepSeekModel::Pro.as_str()) {
            DeepSeekModel::Pro
        } else if config.contains(DeepSeekModel::Flash.as_str()) {
            DeepSeekModel::Flash
        } else {
            return Err(RedactedError::unchanged(ErrorCode::ConfigSyntax));
        };
        Ok(CodexReadEvidence {
            method: "fake codex debug models".into(),
            provider: "deepseek".into(),
            model: model.as_str().into(),
            catalog_loaded: true,
        })
    }

    async fn launch(&self, executable: &Path) -> Result<(), RedactedError> {
        tokio::process::Command::new(executable)
            .arg("app")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|_| RedactedError::unchanged(ErrorCode::CodexLaunchFailed))
    }
}

#[derive(Clone)]
pub(super) struct TestBackend {
    root: PathBuf,
    codex_home: PathBuf,
    data_dir: PathBuf,
    pub(super) codex_executable: PathBuf,
    validator_endpoint: String,
    credentials: TestCredentialStore,
}

impl TestBackend {
    fn config(&self) -> ConfigTransaction {
        ConfigTransaction::new(NativeConfigFilesystem::new(
            self.codex_home.clone(),
            self.data_dir.clone(),
        ))
    }

    fn journal(&self) -> FileOperationJournal {
        FileOperationJournal::new(self.root.join("operations"))
    }

    pub(super) fn environment(&self) -> TestCodexEnvironment {
        TestCodexEnvironment {
            executable: self.codex_executable.clone(),
            codex_home: self.codex_home.clone(),
        }
    }
}

pub(super) async fn test_connect_deepseek<R: tauri::Runtime>(
    app: &AppHandle<R>,
    backend: &TestBackend,
    mut request: ConnectDeepSeekRequest,
) -> Result<ConnectResult, CommandError> {
    let service = ConnectDeepSeek::new(
        backend.environment(),
        DeepSeekResponsesValidator::with_endpoint(&backend.validator_endpoint)
            .map_err(CommandError::from)?,
        backend.credentials.clone(),
        backend.config(),
        backend.journal(),
    );
    let event_app = app.clone();
    let progress = Arc::new(
        move |operation_id: uuid::Uuid, phase: OperationPhase, raw_status: &'static str| {
            let _ = event_app.emit(
                PROGRESS_EVENT,
                ProgressEvent {
                    operation_id: operation_id.to_string(),
                    stage: phase_name(phase),
                    status: if raw_status == "completed" {
                        "completed"
                    } else {
                        "active"
                    },
                    message: "test integration progress",
                },
            );
        },
    );
    let key = request
        .api_key
        .take()
        .map(|mut submitted_key| {
            let bytes = submitted_key.trim().as_bytes().to_vec();
            submitted_key.zeroize();
            SecretKey::new(bytes)
        })
        .transpose()
        .map_err(CommandError::from)?;
    let outcome = service
        .execute_action(
            request.action,
            request.model,
            key,
            &backend.codex_executable,
            progress,
        )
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

pub(super) async fn test_get_deepseek_state(
    backend: &TestBackend,
) -> Result<DeepSeekState, CommandError> {
    let installation = backend.environment().detect().await;
    let key_saved = backend
        .credentials
        .exists()
        .await
        .map_err(CommandError::from)?;
    let record = backend
        .journal()
        .current()
        .await
        .map_err(CommandError::from)?;
    let baseline_available = record.as_ref().is_some_and(|record| {
        record.terminal == Some(OperationTerminalState::Committed)
            && record.snapshot_sha256.is_some()
    });
    let config = backend.config();
    let verified = config
        .current_deepseek_model()
        .ok()
        .flatten()
        .and_then(|model| {
            config
                .verify_for_model(&backend.codex_executable, model)
                .ok()
        });
    let connected = baseline_available && key_saved && verified.is_some();
    let (codex_installed, codex_version, codex_detection_status) = match &installation {
        Ok(item) => (true, Some(item.version.to_string()), "ready"),
        Err(error) if error.code == ErrorCode::CodexVersionTooOld => {
            (false, None, "version_too_old")
        }
        Err(_) => (false, None, "not_found"),
    };
    Ok(DeepSeekState {
        status: if connected {
            "connected"
        } else {
            "not_connected"
        },
        codex_installed,
        codex_version,
        codex_detection_status,
        key_saved,
        baseline_available,
        config_status: if connected { "normal" } else { "unknown" },
        last_verified_at: record.as_ref().map(|item| item.updated_at_epoch_ms),
        current_provider: verified
            .as_ref()
            .and_then(|value| value_without_quotes(value.fields.get("model_provider")?)),
        current_model: verified
            .as_ref()
            .and_then(|value| value_without_quotes(value.fields.get("model")?)),
        restart_required: false,
        incomplete_operation: false,
        error: None,
    })
}

pub(super) async fn test_preview_restore(
    backend: &TestBackend,
) -> Result<RestorePreviewResult, CommandError> {
    RestoreDeepSeek::new(
        backend.credentials.clone(),
        backend.config(),
        backend.journal(),
    )
    .preview()
    .await
    .map(preview_result)
    .map_err(CommandError::from)
}

pub(super) async fn test_restore_deepseek(
    backend: &TestBackend,
    confirm_external_change: bool,
) -> Result<RestoreResult, CommandError> {
    let outcome = RestoreDeepSeek::new(
        backend.credentials.clone(),
        backend.config(),
        backend.journal(),
    )
    .execute(confirm_external_change, Arc::new(|_, _, _| {}))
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

#[cfg(unix)]
#[test]
fn mock_runtime_backend_ipc_runs_five_commands_without_key_leak() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        os::unix::fs::PermissionsExt,
        thread,
    };
    use tauri::{
        WebviewWindowBuilder,
        ipc::{CallbackFn, InvokeBody},
        test,
        webview::InvokeRequest,
    };

    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let codex_home = root.join("home/.codex");
    let data_dir = root.join("app-data/deepseek");
    fs::create_dir_all(&codex_home).unwrap();
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(
        codex_home.join("config.toml"),
        "model = \"original-model\"\n",
    )
    .unwrap();
    let executable = root.join("fake-codex");
    let launch_log = root.join("codex-launch.log");
    fs::write(
        &executable,
        format!("#!/bin/sh\ncase \"$1\" in\n--version) echo 'codex-cli 0.144.0';;\ndebug) echo 'deepseek-v4-flash deepseek-v4-pro';;\napp) echo launched >> '{}';;\nesac\n", launch_log.display()),
    ).unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let secret = format!("tauri-ipc-canary-{}", uuid::Uuid::new_v4());
    let expected_secret = secret.clone();
    let server = thread::spawn(move || {
        for expected_model in ["deepseek-v4-flash", "deepseek-v4-pro"] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 4096];
            let mut expected_len = None;
            loop {
                let read = stream.read(&mut buffer).unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
                if expected_len.is_none()
                    && let Some(header_end) =
                        request.windows(4).position(|window| window == b"\r\n\r\n")
                {
                    let headers = String::from_utf8_lossy(&request[..header_end]);
                    let content_length = headers
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            name.eq_ignore_ascii_case("content-length")
                                .then(|| value.trim().parse::<usize>().ok())
                                .flatten()
                        })
                        .unwrap_or(0);
                    expected_len = Some(header_end + 4 + content_length);
                }
                if expected_len.is_some_and(|length| request.len() >= length) {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&request);
            assert!(request.starts_with("POST /responses "));
            assert!(
                request
                    .to_ascii_lowercase()
                    .contains(&format!("authorization: bearer {expected_secret}"))
            );
            assert!(request.contains(&format!("\"model\":\"{expected_model}\"")));
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").unwrap();
        }
    });

    let backend = TestBackend {
        root: root.join("app-data"),
        codex_home,
        data_dir,
        codex_executable: executable,
        validator_endpoint: endpoint,
        credentials: TestCredentialStore::default(),
    };
    let app = test::mock_builder()
        .manage(AppState {
            operation_lock: Mutex::new(()),
            test_backend: Some(backend),
        })
        .invoke_handler(tauri::generate_handler![
            get_deepseek_state,
            connect_deepseek,
            open_codex,
            preview_restore,
            restore_deepseek
        ])
        .build(test::mock_context(test::noop_assets()))
        .unwrap();
    let webview = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let invoke = |cmd: &str, body: serde_json::Value| {
        test::get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: cmd.into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: "tauri://localhost".parse().unwrap(),
                body: InvokeBody::Json(body),
                headers: Default::default(),
                invoke_key: test::INVOKE_KEY.into(),
            },
        )
        .map(|body| body.deserialize::<serde_json::Value>().unwrap())
    };

    let before = invoke("get_deepseek_state", serde_json::json!({})).unwrap();
    assert_eq!(before["status"], "not_connected");
    assert_eq!(before["codexDetectionStatus"], "ready");
    let connected = invoke(
        "connect_deepseek",
        serde_json::json!({
            "request": {
                "action": "connect",
                "model": "deepseek-v4-flash",
                "apiKey": secret.clone()
            }
        }),
    )
    .unwrap();
    assert_eq!(connected["terminalState"], "Committed");
    assert!(!connected.to_string().contains(&secret));
    let state = invoke("get_deepseek_state", serde_json::json!({})).unwrap();
    assert_eq!(state["status"], "connected");
    assert_eq!(state["currentProvider"], "deepseek");
    assert_eq!(state["currentModel"], "deepseek-v4-flash");
    assert!(!state.to_string().contains(&secret));
    let switched = invoke(
        "connect_deepseek",
        serde_json::json!({
            "request": {
                "action": "switch_model",
                "model": "deepseek-v4-pro"
            }
        }),
    )
    .unwrap();
    assert_eq!(switched["terminalState"], "Committed");
    assert_eq!(switched["evidence"]["model"], "deepseek-v4-pro");
    assert!(!switched.to_string().contains(&secret));
    let pro_state = invoke("get_deepseek_state", serde_json::json!({})).unwrap();
    assert_eq!(pro_state["status"], "connected");
    assert_eq!(pro_state["currentModel"], "deepseek-v4-pro");
    assert_eq!(pro_state["keySaved"], true);
    assert!(!pro_state.to_string().contains(&secret));
    invoke("open_codex", serde_json::json!({})).unwrap();
    let preview = invoke("preview_restore", serde_json::json!({})).unwrap();
    assert_eq!(preview["canRestore"], true);
    assert_eq!(preview["mode"], "direct");
    let restored = invoke(
        "restore_deepseek",
        serde_json::json!({ "confirmExternalChange": false }),
    )
    .unwrap();
    assert_eq!(restored["terminalState"], "RolledBack");
    assert_eq!(restored["configurationVerified"], true);
    assert_eq!(restored["keyDeleted"], true);
    let after = invoke("get_deepseek_state", serde_json::json!({})).unwrap();
    assert_eq!(after["status"], "not_connected");
    let evidence = format!("{connected}{state}{switched}{pro_state}{preview}{restored}{after}");
    assert!(!evidence.contains(&secret));
    server.join().unwrap();
    for _ in 0..20 {
        if launch_log.exists() {
            break;
        }
        thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(launch_log.exists());
}
