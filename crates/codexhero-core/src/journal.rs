use crate::{
    ConfigImpact, ErrorCode, ManagedConfigSnapshot, OperationRecord, RedactedError,
    ports::OperationJournalStore,
};
use async_trait::async_trait;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use uuid::Uuid;
use zeroize::Zeroizing;

#[derive(Debug, Clone)]
pub struct FileOperationJournal {
    directory: PathBuf,
}

impl FileOperationJournal {
    pub fn new(directory: PathBuf) -> Self {
        Self { directory }
    }

    fn operation_dir(&self, operation_id: Uuid) -> PathBuf {
        self.directory.join(operation_id.to_string())
    }

    fn atomic_bytes(&self, path: &Path, bytes: &[u8]) -> Result<(), RedactedError> {
        let parent = path
            .parent()
            .ok_or_else(|| corrupt(ConfigImpact::NeedsAttention))?;
        reject_managed_links(&self.directory, path)?;
        private_directory(&self.directory, parent)?;
        let mut temporary =
            NamedTempFile::new_in(parent).map_err(|_| corrupt(ConfigImpact::NeedsAttention))?;
        private_file(temporary.path())?;
        temporary
            .write_all(bytes)
            .map_err(|_| corrupt(ConfigImpact::NeedsAttention))?;
        temporary
            .as_file()
            .sync_all()
            .map_err(|_| corrupt(ConfigImpact::NeedsAttention))?;
        temporary
            .persist(path)
            .map_err(|_| corrupt(ConfigImpact::NeedsAttention))?;
        private_file(path)?;
        #[cfg(unix)]
        fs::File::open(parent)
            .and_then(|directory| directory.sync_all())
            .map_err(|_| corrupt(ConfigImpact::NeedsAttention))?;
        Ok(())
    }

    fn atomic_json<T: serde::Serialize>(
        &self,
        path: &Path,
        value: &T,
    ) -> Result<(), RedactedError> {
        let bytes = Zeroizing::new(
            serde_json::to_vec_pretty(value).map_err(|_| corrupt(ConfigImpact::NeedsAttention))?,
        );
        self.atomic_bytes(path, &bytes)
    }

    fn atomic_snapshot<T: serde::Serialize>(
        &self,
        path: &Path,
        value: &T,
    ) -> Result<(), RedactedError> {
        let plaintext = Zeroizing::new(
            serde_json::to_vec_pretty(value).map_err(|_| corrupt(ConfigImpact::NeedsAttention))?,
        );
        let protected = protect_snapshot_bytes(&plaintext)?;
        self.atomic_bytes(path, &protected)
    }

    pub async fn save_snapshot(
        &self,
        operation_id: Uuid,
        snapshot: &ManagedConfigSnapshot,
    ) -> Result<(), RedactedError> {
        self.atomic_snapshot(
            &self.operation_dir(operation_id).join("snapshot.json"),
            snapshot,
        )
    }

    pub async fn load_snapshot(
        &self,
        operation_id: Uuid,
    ) -> Result<ManagedConfigSnapshot, RedactedError> {
        let bytes = checked_read(
            &self.directory,
            &self.operation_dir(operation_id).join("snapshot.json"),
        )?;
        let plaintext = unprotect_snapshot_bytes(&bytes)?;
        serde_json::from_slice(&plaintext).map_err(|_| corrupt(ConfigImpact::NeedsAttention))
    }

    pub async fn save_rollback_snapshot(
        &self,
        operation_id: Uuid,
        snapshot: &ManagedConfigSnapshot,
    ) -> Result<(), RedactedError> {
        self.atomic_snapshot(
            &self
                .operation_dir(operation_id)
                .join("rollback-snapshot.json"),
            snapshot,
        )
    }

    pub async fn load_rollback_snapshot(
        &self,
        operation_id: Uuid,
    ) -> Result<ManagedConfigSnapshot, RedactedError> {
        let bytes = checked_read(
            &self.directory,
            &self
                .operation_dir(operation_id)
                .join("rollback-snapshot.json"),
        )?;
        let plaintext = unprotect_snapshot_bytes(&bytes)?;
        serde_json::from_slice(&plaintext).map_err(|_| corrupt(ConfigImpact::NeedsAttention))
    }
}

fn private_directory(root: &Path, path: &Path) -> Result<(), RedactedError> {
    reject_managed_links(root, path)?;
    fs::create_dir_all(path).map_err(|_| corrupt(ConfigImpact::NeedsAttention))?;
    reject_managed_links(root, path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .map_err(|_| corrupt(ConfigImpact::NeedsAttention))?;
    }
    Ok(())
}

fn checked_read(root: &Path, path: &Path) -> Result<Vec<u8>, RedactedError> {
    reject_managed_links(root, path)?;
    let metadata = fs::symlink_metadata(path).map_err(|_| corrupt(ConfigImpact::NeedsAttention))?;
    if !metadata.is_file() || is_link_or_reparse(&metadata) {
        return Err(corrupt(ConfigImpact::NeedsAttention));
    }
    fs::read(path).map_err(|_| corrupt(ConfigImpact::NeedsAttention))
}

fn reject_link_or_reparse(path: &Path) -> Result<(), RedactedError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if is_link_or_reparse(&metadata) => Err(corrupt(ConfigImpact::NeedsAttention)),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(corrupt(ConfigImpact::NeedsAttention)),
    }
}

fn reject_managed_links(root: &Path, path: &Path) -> Result<(), RedactedError> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| corrupt(ConfigImpact::NeedsAttention))?;
    let mut candidate = root.to_path_buf();
    reject_link_or_reparse(&candidate)?;
    for component in relative.components() {
        candidate.push(component);
        reject_link_or_reparse(&candidate)?;
    }
    Ok(())
}

fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(not(windows))]
fn protect_snapshot_bytes(bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>, RedactedError> {
    Ok(Zeroizing::new(bytes.to_vec()))
}

#[cfg(not(windows))]
fn unprotect_snapshot_bytes(bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>, RedactedError> {
    Ok(Zeroizing::new(bytes.to_vec()))
}

#[cfg(windows)]
const DPAPI_MAGIC: &[u8] = b"CHDPAPI1";

#[cfg(windows)]
fn protect_snapshot_bytes(bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>, RedactedError> {
    // Directory ACL inheritance is not treated as the confidentiality boundary. Snapshot payloads
    // are bound to the current Windows user with DPAPI and fail closed if DPAPI is unavailable.
    let protected = windows_dpapi(bytes, true)?;
    let mut encoded = Vec::with_capacity(DPAPI_MAGIC.len() + protected.len());
    encoded.extend_from_slice(DPAPI_MAGIC);
    encoded.extend_from_slice(&protected);
    Ok(Zeroizing::new(encoded))
}

#[cfg(windows)]
fn unprotect_snapshot_bytes(bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>, RedactedError> {
    let protected = bytes
        .strip_prefix(DPAPI_MAGIC)
        .ok_or_else(|| corrupt(ConfigImpact::NeedsAttention))?;
    windows_dpapi(protected, false)
}

#[cfg(windows)]
fn windows_dpapi(bytes: &[u8], protect: bool) -> Result<Zeroizing<Vec<u8>>, RedactedError> {
    use std::{
        os::windows::process::CommandExt,
        process::{Command, Stdio},
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let system_root =
        std::env::var_os("SystemRoot").ok_or_else(|| corrupt(ConfigImpact::NeedsAttention))?;
    let powershell = PathBuf::from(system_root)
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe");
    let metadata =
        fs::symlink_metadata(&powershell).map_err(|_| corrupt(ConfigImpact::NeedsAttention))?;
    if !metadata.is_file() || is_link_or_reparse(&metadata) {
        return Err(corrupt(ConfigImpact::NeedsAttention));
    }

    let operation = if protect { "Protect" } else { "Unprotect" };
    let script = format!(
        concat!(
            "$ErrorActionPreference='Stop';Add-Type -AssemblyName System.Security;",
            "$m=New-Object IO.MemoryStream;",
            "[Console]::OpenStandardInput().CopyTo($m);$d=$m.ToArray();$r=$null;try{{",
            "$r=[Security.Cryptography.ProtectedData]::{operation}($d,$null,",
            "[Security.Cryptography.DataProtectionScope]::CurrentUser);",
            "$o=[Console]::OpenStandardOutput();$o.Write($r,0,$r.Length);$o.Flush()",
            "}}finally{{if($d){{[Array]::Clear($d,0,$d.Length)}};",
            "if($r){{[Array]::Clear($r,0,$r.Length)}};",
            "if($m){{$b=$m.GetBuffer();[Array]::Clear($b,0,$b.Length);$m.Dispose()}}}}"
        ),
        operation = operation,
    );
    let mut child = Command::new(powershell)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &script,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|_| corrupt(ConfigImpact::NeedsAttention))?;
    let write_result = child
        .stdin
        .take()
        .ok_or_else(|| corrupt(ConfigImpact::NeedsAttention))
        .and_then(|mut stdin| {
            stdin
                .write_all(bytes)
                .map_err(|_| corrupt(ConfigImpact::NeedsAttention))
        });
    if let Err(error) = write_result {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    let output = child
        .wait_with_output()
        .map_err(|_| corrupt(ConfigImpact::NeedsAttention))?;
    if !output.status.success() {
        return Err(corrupt(ConfigImpact::NeedsAttention));
    }
    Ok(Zeroizing::new(output.stdout))
}

fn private_file(path: &Path) -> Result<(), RedactedError> {
    reject_link_or_reparse(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|_| corrupt(ConfigImpact::NeedsAttention))?;
    }
    Ok(())
}

fn corrupt(impact: ConfigImpact) -> RedactedError {
    RedactedError::new(
        ErrorCode::SnapshotCorrupt,
        impact,
        "操作日志或配置快照损坏。",
        "请停止自动操作并导出脱敏诊断。",
    )
}

#[async_trait]
impl OperationJournalStore for FileOperationJournal {
    async fn current(&self) -> Result<Option<OperationRecord>, RedactedError> {
        reject_managed_links(&self.directory, &self.directory)?;
        let path = self.directory.join("current.json");
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(corrupt(ConfigImpact::NeedsAttention)),
            Ok(_) => {}
        }
        match checked_read(&self.directory, &path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|_| corrupt(ConfigImpact::NeedsAttention)),
            Err(error) => Err(error),
        }
    }

    async fn save(&self, record: &OperationRecord) -> Result<(), RedactedError> {
        self.atomic_json(
            &self.operation_dir(record.operation_id).join("record.json"),
            record,
        )?;
        self.atomic_json(&self.directory.join("current.json"), record)
    }

    async fn load(&self, operation_id: Uuid) -> Result<OperationRecord, RedactedError> {
        let bytes = checked_read(
            &self.directory,
            &self.operation_dir(operation_id).join("record.json"),
        )?;
        serde_json::from_slice(&bytes).map_err(|_| corrupt(ConfigImpact::NeedsAttention))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ConfigWriteState, CredentialOperationState, ManagedConfigSnapshot, ManagedConfigValues,
        OperationKind, OperationPhase, ResourceWriteState,
    };

    #[tokio::test]
    async fn journal_round_trips_without_secrets() {
        let root = tempfile::tempdir().unwrap();
        let journal = FileOperationJournal::new(root.path().to_path_buf());
        let record = OperationRecord {
            operation_id: Uuid::new_v4(),
            operation_kind: OperationKind::Connect,
            updated_at_epoch_ms: 1_786_600_000_000,
            phase: OperationPhase::ProtectConfiguration,
            terminal: None,
            snapshot_sha256: Some("hash".into()),
            rollback_snapshot_sha256: None,
            previous_committed_operation_id: None,
            credential_existed_before: None,
            credential_backup_pending: false,
            credential_operation_state: CredentialOperationState::Unknown,
            config_write_state: ConfigWriteState::Unknown,
            config_resource_state: ResourceWriteState::Unknown,
            models_resource_state: ResourceWriteState::Unknown,
            config_before_sha256: None,
            models_before_sha256: None,
            config_after_sha256: None,
            models_after_sha256: None,
            restore_source_operation_id: None,
            restore_mode: None,
            restore_external_change_confirmed: false,
            restore_selected_fields: vec![],
            restore_key_delete_requested: false,
            restore_key_deleted: false,
            written: Some(ManagedConfigValues::empty()),
            diagnostic_id: None,
        };
        journal.save(&record).await.unwrap();
        assert_eq!(journal.load(record.operation_id).await.unwrap(), record);
        let raw = fs::read_to_string(root.path().join("current.json")).unwrap();
        assert!(!raw.contains("api_key"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn p0_journal_and_snapshot_paths_use_private_unix_permissions() {
        use std::os::unix::fs::PermissionsExt;

        fn mode(path: &Path) -> u32 {
            fs::metadata(path).unwrap().permissions().mode() & 0o777
        }

        let root = tempfile::tempdir().unwrap();
        let journal_dir = root.path().join("operations");
        let journal = FileOperationJournal::new(journal_dir.clone());
        let operation_id = Uuid::new_v4();
        let record = OperationRecord {
            operation_id,
            operation_kind: OperationKind::Connect,
            updated_at_epoch_ms: 1_786_600_000_000,
            phase: OperationPhase::ProtectConfiguration,
            terminal: None,
            snapshot_sha256: Some("hash".into()),
            rollback_snapshot_sha256: None,
            previous_committed_operation_id: None,
            credential_existed_before: None,
            credential_backup_pending: false,
            credential_operation_state: CredentialOperationState::Unknown,
            config_write_state: ConfigWriteState::Unknown,
            config_resource_state: ResourceWriteState::Unknown,
            models_resource_state: ResourceWriteState::Unknown,
            config_before_sha256: None,
            models_before_sha256: None,
            config_after_sha256: None,
            models_after_sha256: None,
            restore_source_operation_id: None,
            restore_mode: None,
            restore_external_change_confirmed: false,
            restore_selected_fields: vec![],
            restore_key_delete_requested: false,
            restore_key_deleted: false,
            written: Some(ManagedConfigValues::empty()),
            diagnostic_id: None,
        };
        let snapshot = ManagedConfigSnapshot {
            config_existed: false,
            models_existed: false,
            before: ManagedConfigValues::empty(),
            config_bytes: None,
            models_bytes: None,
            config_sha256: None,
            models_sha256: None,
        };

        journal.save(&record).await.unwrap();
        journal
            .save_snapshot(operation_id, &snapshot)
            .await
            .unwrap();

        let operation_dir = journal_dir.join(operation_id.to_string());
        assert_eq!(
            mode(&journal_dir),
            0o700,
            "journal directory must be private"
        );
        assert_eq!(
            mode(&operation_dir),
            0o700,
            "operation snapshot directory must be private"
        );
        assert_eq!(
            mode(&journal_dir.join("current.json")),
            0o600,
            "current journal pointer must be private"
        );
        assert_eq!(
            mode(&operation_dir.join("record.json")),
            0o600,
            "operation record must be private"
        );
        assert_eq!(
            mode(&operation_dir.join("snapshot.json")),
            0o600,
            "configuration snapshot must be private"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn journal_refuses_symlink_targets_without_touching_destination() {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir().unwrap();
        let journal_dir = root.path().join("operations");
        fs::create_dir(&journal_dir).unwrap();
        let outside = root.path().join("outside.json");
        fs::write(&outside, b"unchanged").unwrap();
        symlink(&outside, journal_dir.join("current.json")).unwrap();

        let journal = FileOperationJournal::new(journal_dir);
        let record = OperationRecord {
            operation_id: Uuid::new_v4(),
            operation_kind: OperationKind::Connect,
            updated_at_epoch_ms: 1_786_600_000_000,
            phase: OperationPhase::ProtectConfiguration,
            terminal: None,
            snapshot_sha256: None,
            rollback_snapshot_sha256: None,
            previous_committed_operation_id: None,
            credential_existed_before: None,
            credential_backup_pending: false,
            credential_operation_state: CredentialOperationState::Unknown,
            config_write_state: ConfigWriteState::Unknown,
            config_resource_state: ResourceWriteState::Unknown,
            models_resource_state: ResourceWriteState::Unknown,
            config_before_sha256: None,
            models_before_sha256: None,
            config_after_sha256: None,
            models_after_sha256: None,
            restore_source_operation_id: None,
            restore_mode: None,
            restore_external_change_confirmed: false,
            restore_selected_fields: vec![],
            restore_key_delete_requested: false,
            restore_key_deleted: false,
            written: None,
            diagnostic_id: None,
        };

        assert!(journal.save(&record).await.is_err());
        assert_eq!(fs::read(&outside).unwrap(), b"unchanged");
        assert!(journal.current().await.is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn journal_refuses_symlinked_operation_directory() {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir().unwrap();
        let outside = root.path().join("outside");
        fs::create_dir(&outside).unwrap();
        let journal_dir = root.path().join("operations");
        symlink(&outside, &journal_dir).unwrap();
        let journal = FileOperationJournal::new(journal_dir);

        assert!(journal.current().await.is_err());

        let result = journal
            .save_snapshot(
                Uuid::new_v4(),
                &ManagedConfigSnapshot {
                    config_existed: false,
                    models_existed: false,
                    before: ManagedConfigValues::empty(),
                    config_bytes: None,
                    models_bytes: None,
                    config_sha256: None,
                    models_sha256: None,
                },
            )
            .await;

        assert!(result.is_err());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn windows_snapshot_codec_interface_is_present() {
        type SnapshotCodec = fn(&[u8]) -> Result<Zeroizing<Vec<u8>>, RedactedError>;

        let _: SnapshotCodec = protect_snapshot_bytes;
        let _: SnapshotCodec = unprotect_snapshot_bytes;
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_snapshot_is_dpapi_protected_and_round_trips() {
        let root = tempfile::tempdir().unwrap();
        let journal = FileOperationJournal::new(root.path().join("operations"));
        let operation_id = Uuid::new_v4();
        let snapshot = ManagedConfigSnapshot {
            config_existed: true,
            models_existed: false,
            before: ManagedConfigValues::empty(),
            config_bytes: Some(b"sensitive-snapshot-canary".to_vec()),
            models_bytes: None,
            config_sha256: None,
            models_sha256: None,
        };

        journal
            .save_snapshot(operation_id, &snapshot)
            .await
            .unwrap();
        let path = journal.operation_dir(operation_id).join("snapshot.json");
        let raw = fs::read(path).unwrap();
        assert!(raw.starts_with(DPAPI_MAGIC));
        assert!(
            !raw.windows(b"sensitive-snapshot-canary".len())
                .any(|window| window == b"sensitive-snapshot-canary")
        );
        assert_eq!(journal.load_snapshot(operation_id).await.unwrap(), snapshot);
    }
}
