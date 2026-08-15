use crate::{
    CompatibilityManifest, ConfigImpact, DeepSeekModel, ErrorCode, ManagedConfigSnapshot,
    ManagedConfigValues, OFFICIAL_MODELS_JSON, RedactedError, RestoreChangeCategory, RestoreField,
    RestoreMode, RestorePreview,
};
use sha2::{Digest, Sha256};
#[cfg(any(not(windows), test))]
use std::fs::File;
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use toml_edit::{Array, DocumentMut, Item, Value, value};

const MANAGED_FIELDS: &[&str] = &[
    "model",
    "model_provider",
    "profile",
    "oss_provider",
    "openai_base_url",
    "preferred_auth_method",
    "forced_login_method",
    "model_reasoning_effort",
    "model_catalog_json",
    "model_context_window",
    "model_auto_compact_token_limit",
    "model_auto_compact_token_limit_scope",
    "base_instructions",
    "model_instructions_file",
    "compact_prompt",
    "experimental_compact_prompt_file",
    "service_tier",
    "model_verbosity",
    "model_reasoning_summary",
    "plan_mode_reasoning_effort",
    "experimental_use_unified_exec_tool",
    "model_providers.deepseek.name",
    "model_providers.deepseek.base_url",
    "model_providers.deepseek.wire_api",
    "model_providers.deepseek.env_key",
    "model_providers.deepseek.experimental_bearer_token",
    "model_providers.deepseek.requires_openai_auth",
    "model_providers.deepseek.auth.command",
    "model_providers.deepseek.auth.args",
    "model_providers.deepseek.auth.timeout_ms",
    "model_providers.deepseek.auth.refresh_interval_ms",
];

#[derive(Debug, Clone)]
pub struct NativeConfigFilesystem {
    pub codex_home: PathBuf,
    pub data_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilesystemIdentity {
    config_parent: PathBuf,
    models_parent: PathBuf,
    #[cfg(windows)]
    config_parent_file_id: Option<u64>,
    #[cfg(windows)]
    config_parent_volume_serial: Option<u32>,
    #[cfg(windows)]
    models_parent_file_id: Option<u64>,
    #[cfg(windows)]
    models_parent_volume_serial: Option<u32>,
}

impl NativeConfigFilesystem {
    pub fn new(codex_home: PathBuf, data_dir: PathBuf) -> Self {
        Self {
            codex_home,
            data_dir,
        }
    }
    pub fn config_path(&self) -> PathBuf {
        self.codex_home.join("config.toml")
    }
    pub fn models_path(&self) -> PathBuf {
        self.data_dir.join("deepseek-models.json")
    }

    fn prepare_write_directories(&self) -> Result<(), RedactedError> {
        for directory in [&self.codex_home, &self.data_dir] {
            Self::reject_unsafe_components(directory)?;
            match fs::symlink_metadata(directory) {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    return Err(RedactedError::new(
                        ErrorCode::PermissionDenied,
                        ConfigImpact::Unchanged,
                        "配置目录是符号链接，已拒绝写入。",
                        "请恢复真实目录后重试。",
                    ));
                }
                Ok(metadata) if !metadata.is_dir() => {
                    return Err(RedactedError::new(
                        ErrorCode::PermissionDenied,
                        ConfigImpact::Unchanged,
                        "配置目录路径不是目录。",
                        "请修复路径后重试。",
                    ));
                }
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    fs::create_dir_all(directory).map_err(map_io)?;
                }
                Err(error) => return Err(map_io(error)),
            }
            let metadata = fs::symlink_metadata(directory).map_err(map_io)?;
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(RedactedError::new(
                    ErrorCode::PermissionDenied,
                    ConfigImpact::Unchanged,
                    "无法安全创建配置目录。",
                    "请检查目录权限后重试。",
                ));
            }
        }
        Ok(())
    }

    fn identity(&self) -> Result<FilesystemIdentity, RedactedError> {
        let config_parent = self
            .config_path()
            .parent()
            .ok_or_else(|| RedactedError::unchanged(ErrorCode::PermissionDenied))?
            .canonicalize()
            .map_err(map_io)?;
        let models_parent = self
            .models_path()
            .parent()
            .ok_or_else(|| RedactedError::unchanged(ErrorCode::PermissionDenied))?
            .canonicalize()
            .map_err(map_io)?;
        Self::reject_unsafe_components(&config_parent)?;
        Self::reject_unsafe_components(&models_parent)?;
        #[cfg(windows)]
        {
            let config_identity = codexhero_platform_fs::windows_file_identity(&config_parent)
                .map_err(map_platform_identity_error)?;
            let models_identity = codexhero_platform_fs::windows_file_identity(&models_parent)
                .map_err(map_platform_identity_error)?;
            Ok(FilesystemIdentity {
                config_parent,
                models_parent,
                config_parent_file_id: Some(config_identity.file_index),
                config_parent_volume_serial: Some(config_identity.volume_serial_number),
                models_parent_file_id: Some(models_identity.file_index),
                models_parent_volume_serial: Some(models_identity.volume_serial_number),
            })
        }
        #[cfg(not(windows))]
        Ok(FilesystemIdentity {
            config_parent,
            models_parent,
        })
    }

    fn verify_identity(&self, expected: &FilesystemIdentity) -> Result<(), RedactedError> {
        if self.identity()? == *expected {
            Ok(())
        } else {
            Err(RedactedError::new(
                ErrorCode::ExternalConflict,
                ConfigImpact::NeedsAttention,
                "配置目录身份在事务期间发生变化。",
                "请停止自动操作并检查目录重解析点。",
            ))
        }
    }

    fn checked_read(path: &Path) -> Result<Option<Vec<u8>>, RedactedError> {
        Self::reject_unsafe_components(path)?;
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.file_type().is_symlink() => Err(RedactedError::new(
                ErrorCode::PermissionDenied,
                ConfigImpact::Unchanged,
                "配置路径是符号链接，已拒绝写入。",
                "请移除符号链接后重试。",
            )),
            Ok(metadata) if !metadata.is_file() => Err(RedactedError::new(
                ErrorCode::PermissionDenied,
                ConfigImpact::Unchanged,
                "配置路径不是普通文件。",
                "请修复路径后重试。",
            )),
            Ok(_) => fs::read(path).map(Some).map_err(map_io),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(map_io(error)),
        }
    }

    fn atomic_write(
        path: &Path,
        bytes: &[u8],
        expected_sha256: Option<&str>,
        identity_check: impl Fn() -> Result<(), RedactedError>,
        pre_persist_check: impl Fn() -> Result<(), RedactedError>,
    ) -> Result<(), RedactedError> {
        let parent = path
            .parent()
            .ok_or_else(|| RedactedError::unchanged(ErrorCode::PermissionDenied))?;
        fs::create_dir_all(parent).map_err(map_io)?;
        let expected_parent_identity = parent_identity(parent)?;
        let verify_parent = || {
            if parent_identity(parent)? == expected_parent_identity {
                Ok(())
            } else {
                Err(RedactedError::new(
                    ErrorCode::ExternalConflict,
                    ConfigImpact::NeedsAttention,
                    "配置目录身份在原子写入期间发生变化。",
                    "请停止自动操作并检查目录重解析点。",
                ))
            }
        };
        identity_check()?;
        verify_parent()?;
        Self::reject_unsafe_components(parent)?;
        if fs::symlink_metadata(parent)
            .map_err(map_io)?
            .file_type()
            .is_symlink()
        {
            return Err(RedactedError::new(
                ErrorCode::PermissionDenied,
                ConfigImpact::Unchanged,
                "目标目录是符号链接。",
                "请恢复真实目录后重试。",
            ));
        }
        let mut temporary = NamedTempFile::new_in(parent).map_err(map_io)?;
        identity_check()?;
        verify_parent()?;
        temporary.write_all(bytes).map_err(map_io)?;
        temporary.as_file().sync_all().map_err(map_io)?;
        Self::reject_unsafe_components(parent)?;
        identity_check()?;
        verify_parent()?;
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.file_type().is_symlink() || is_windows_reparse(&metadata) => {
                return Err(RedactedError::unchanged(ErrorCode::PermissionDenied));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(map_io(error)),
        }
        pre_persist_check()?;
        drop(temporary);
        codexhero_platform_fs::replace_if_unchanged(path, bytes, expected_sha256)
            .map_err(map_platform_replace_error)?;
        identity_check()?;
        verify_parent()?;
        sync_parent_directory(parent)?;
        Ok(())
    }

    fn atomic_delete(path: &Path, expected_sha256: &str) -> Result<(), RedactedError> {
        Self::reject_unsafe_components(path)?;
        codexhero_platform_fs::delete_if_unchanged(path, expected_sha256)
            .map_err(map_platform_replace_error)?;
        let parent = path
            .parent()
            .ok_or_else(|| RedactedError::unchanged(ErrorCode::PermissionDenied))?;
        sync_parent_directory(parent)
    }

    fn reject_unsafe_components(path: &Path) -> Result<(), RedactedError> {
        #[cfg(windows)]
        {
            // `PathBuf::push` cannot safely probe an absolute Windows path one component at a
            // time: the prefix component is `D:` rather than the rooted `D:\\`. Inspect the full
            // lexical path and each complete ancestor instead, including any existing final file.
            for current in path.ancestors() {
                match fs::symlink_metadata(current) {
                    Ok(metadata)
                        if metadata.file_type().is_symlink() || is_windows_reparse(&metadata) =>
                    {
                        return Err(RedactedError::new(
                            ErrorCode::PermissionDenied,
                            ConfigImpact::Unchanged,
                            "配置路径包含重解析点，已拒绝访问。",
                            "请使用不含 junction 或符号链接的真实目录。",
                        ));
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(map_io(error)),
                }
            }
        }
        #[cfg(not(windows))]
        let _ = path;
        Ok(())
    }

    fn restore_file(path: &Path, existed: bool, bytes: Option<&[u8]>) -> Result<(), RedactedError> {
        if existed {
            let expected = NativeConfigFilesystem::checked_read(path)?
                .as_deref()
                .map(sha256);
            Self::atomic_write(
                path,
                bytes.ok_or_else(|| {
                    RedactedError::new(
                        ErrorCode::SnapshotCorrupt,
                        ConfigImpact::NeedsAttention,
                        "配置快照损坏。",
                        "请导出脱敏诊断并停止自动操作。",
                    )
                })?,
                expected.as_deref(),
                || Ok(()),
                || Ok(()),
            )
        } else {
            match Self::checked_read(path)? {
                Some(current) => Self::atomic_delete(path, &sha256(&current)),
                None => Ok(()),
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParentIdentity {
    canonical: PathBuf,
    #[cfg(windows)]
    volume_serial: Option<u32>,
    #[cfg(windows)]
    file_index: Option<u64>,
}

fn parent_identity(path: &Path) -> Result<ParentIdentity, RedactedError> {
    let canonical = path.canonicalize().map_err(map_io)?;
    #[cfg(windows)]
    {
        let identity = codexhero_platform_fs::windows_file_identity(&canonical)
            .map_err(map_platform_identity_error)?;
        Ok(ParentIdentity {
            canonical,
            volume_serial: Some(identity.volume_serial_number),
            file_index: Some(identity.file_index),
        })
    }
    #[cfg(not(windows))]
    Ok(ParentIdentity { canonical })
}

#[cfg(not(windows))]
fn sync_parent_directory(path: &Path) -> Result<(), RedactedError> {
    File::open(path)
        .and_then(|file| file.sync_all())
        .map_err(map_io)
}

#[cfg(windows)]
fn sync_parent_directory(_: &Path) -> Result<(), RedactedError> {
    // Windows does not let std::fs::File open a directory for sync_all. File content is flushed
    // before the atomic Win32 replacement; NTFS journals the resulting directory metadata.
    Ok(())
}

#[cfg(windows)]
fn is_windows_reparse(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_windows_reparse(_: &fs::Metadata) -> bool {
    false
}

fn map_io(error: std::io::Error) -> RedactedError {
    let code = if error.kind() == std::io::ErrorKind::PermissionDenied {
        ErrorCode::PermissionDenied
    } else {
        ErrorCode::Unknown
    };
    RedactedError::new(
        code,
        ConfigImpact::Unchanged,
        "无法安全访问 Codex 配置。",
        "请检查文件权限后重试。",
    )
}

fn external_write_conflict() -> RedactedError {
    RedactedError::new(
        ErrorCode::ExternalConflict,
        ConfigImpact::NeedsAttention,
        "配置在原子替换期间被其他程序修改。",
        "请检查冲突后重试。",
    )
}

fn map_platform_replace_error(error: codexhero_platform_fs::ReplaceError) -> RedactedError {
    match error {
        codexhero_platform_fs::ReplaceError::ExternalConflict => external_write_conflict(),
        codexhero_platform_fs::ReplaceError::NeedsAttention(_) => RedactedError::new(
            ErrorCode::RollbackFailed,
            ConfigImpact::NeedsAttention,
            "原子配置操作冲突且自动换回失败，已保留恢复证据。",
            "请停止自动操作并导出脱敏诊断。",
        ),
        codexhero_platform_fs::ReplaceError::Unavailable => {
            RedactedError::unchanged(ErrorCode::PermissionDenied)
        }
        #[cfg(target_os = "windows")]
        codexhero_platform_fs::ReplaceError::Windows(_) => {
            RedactedError::unchanged(ErrorCode::PermissionDenied)
        }
    }
}

#[cfg(windows)]
fn map_platform_identity_error(_: codexhero_platform_fs::ReplaceError) -> RedactedError {
    RedactedError::new(
        ErrorCode::PermissionDenied,
        ConfigImpact::Unchanged,
        "无法安全确认配置目录身份。",
        "请检查目录权限和重解析点后重试。",
    )
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn parse_config(bytes: &[u8]) -> Result<DocumentMut, RedactedError> {
    std::str::from_utf8(bytes)
        .map_err(|_| RedactedError::unchanged(ErrorCode::ConfigSyntax))?
        .parse::<DocumentMut>()
        .map_err(|_| {
            RedactedError::new(
                ErrorCode::ConfigSyntax,
                ConfigImpact::Unchanged,
                "Codex 配置语法错误。",
                "请修复 config.toml 后重试。",
            )
        })
}

fn item_at<'a>(doc: &'a DocumentMut, path: &str) -> Option<&'a Item> {
    let mut item = doc.as_item();
    for segment in path.split('.') {
        item = item.get(segment)?;
    }
    Some(item)
}

fn managed_values(doc: &DocumentMut) -> ManagedConfigValues {
    let fields = MANAGED_FIELDS
        .iter()
        .map(|field| {
            let current = item_at(doc, field)
                .filter(|item| !item.is_none())
                .and_then(Item::as_value)
                .map(|value| {
                    let mut value = value.clone();
                    value.decor_mut().clear();
                    value.to_string()
                });
            ((*field).to_string(), current)
        })
        .collect();
    ManagedConfigValues { fields }
}

fn assign(doc: &mut DocumentMut, path: &str, item: Item) {
    match path {
        "model" => doc["model"] = item,
        "model_provider" => doc["model_provider"] = item,
        "profile" => doc["profile"] = item,
        "oss_provider" => doc["oss_provider"] = item,
        "openai_base_url" => doc["openai_base_url"] = item,
        "preferred_auth_method" => doc["preferred_auth_method"] = item,
        "forced_login_method" => doc["forced_login_method"] = item,
        "model_reasoning_effort" => doc["model_reasoning_effort"] = item,
        "model_catalog_json" => doc["model_catalog_json"] = item,
        "model_context_window" => doc["model_context_window"] = item,
        "model_auto_compact_token_limit" => doc["model_auto_compact_token_limit"] = item,
        "model_auto_compact_token_limit_scope" => {
            doc["model_auto_compact_token_limit_scope"] = item
        }
        "base_instructions" => doc["base_instructions"] = item,
        "model_instructions_file" => doc["model_instructions_file"] = item,
        "compact_prompt" => doc["compact_prompt"] = item,
        "experimental_compact_prompt_file" => doc["experimental_compact_prompt_file"] = item,
        "service_tier" => doc["service_tier"] = item,
        "model_verbosity" => doc["model_verbosity"] = item,
        "model_reasoning_summary" => doc["model_reasoning_summary"] = item,
        "plan_mode_reasoning_effort" => doc["plan_mode_reasoning_effort"] = item,
        "experimental_use_unified_exec_tool" => doc["experimental_use_unified_exec_tool"] = item,
        "model_providers.deepseek.name" => doc["model_providers"]["deepseek"]["name"] = item,
        "model_providers.deepseek.base_url" => {
            doc["model_providers"]["deepseek"]["base_url"] = item
        }
        "model_providers.deepseek.wire_api" => {
            doc["model_providers"]["deepseek"]["wire_api"] = item
        }
        "model_providers.deepseek.env_key" => doc["model_providers"]["deepseek"]["env_key"] = item,
        "model_providers.deepseek.experimental_bearer_token" => {
            doc["model_providers"]["deepseek"]["experimental_bearer_token"] = item
        }
        "model_providers.deepseek.requires_openai_auth" => {
            doc["model_providers"]["deepseek"]["requires_openai_auth"] = item
        }
        "model_providers.deepseek.auth.command" => {
            doc["model_providers"]["deepseek"]["auth"]["command"] = item
        }
        "model_providers.deepseek.auth.args" => {
            doc["model_providers"]["deepseek"]["auth"]["args"] = item
        }
        "model_providers.deepseek.auth.timeout_ms" => {
            doc["model_providers"]["deepseek"]["auth"]["timeout_ms"] = item
        }
        "model_providers.deepseek.auth.refresh_interval_ms" => {
            doc["model_providers"]["deepseek"]["auth"]["refresh_interval_ms"] = item
        }
        _ => unreachable!("fixed managed field"),
    }
}

fn restore_item(
    doc: &mut DocumentMut,
    path: &str,
    serialized: Option<&str>,
) -> Result<(), RedactedError> {
    let Some(serialized) = serialized else {
        remove_path_and_prune_empty_parents(
            doc.as_item_mut(),
            &path.split('.').collect::<Vec<_>>(),
        );
        return Ok(());
    };
    let item = Item::Value(serialized.parse::<Value>().map_err(|_| {
        RedactedError::new(
            ErrorCode::SnapshotCorrupt,
            ConfigImpact::NeedsAttention,
            "配置快照损坏。",
            "请停止自动恢复并导出诊断。",
        )
    })?);
    assign(doc, path, item);
    Ok(())
}

fn remove_path_and_prune_empty_parents(item: &mut Item, path: &[&str]) -> bool {
    let Some(table) = item.as_table_like_mut() else {
        return false;
    };
    let Some((segment, remaining)) = path.split_first() else {
        return table.is_empty();
    };

    if remaining.is_empty() {
        table.remove(segment);
    } else {
        let prune_child = table
            .get_mut(segment)
            .is_some_and(|child| remove_path_and_prune_empty_parents(child, remaining));
        if prune_child {
            table.remove(segment);
        }
    }

    table.is_empty()
}

#[derive(Debug, Clone)]
pub struct ConfigTransaction {
    filesystem: NativeConfigFilesystem,
}

#[derive(Debug, Clone)]
pub struct ApplyPlan {
    config_bytes: Vec<u8>,
    models_bytes: Vec<u8>,
    pub config_sha256: String,
    pub models_sha256: String,
    pub written: ManagedConfigValues,
    helper_path: PathBuf,
    filesystem_identity: FilesystemIdentity,
    config_before_sha256: Option<String>,
    models_before_sha256: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RestorePlan {
    config: (bool, Option<Vec<u8>>),
    models: (bool, Option<Vec<u8>>),
    pub config_sha256: Option<String>,
    pub models_sha256: Option<String>,
    pub preview: RestorePreview,
    filesystem_identity: FilesystemIdentity,
    config_before_sha256: Option<String>,
    models_before_sha256: Option<String>,
}

impl ConfigTransaction {
    pub fn new(filesystem: NativeConfigFilesystem) -> Self {
        Self { filesystem }
    }

    pub fn capture(&self) -> Result<ManagedConfigSnapshot, RedactedError> {
        let config_bytes = NativeConfigFilesystem::checked_read(&self.filesystem.config_path())?;
        let models_bytes = NativeConfigFilesystem::checked_read(&self.filesystem.models_path())?;
        let document = parse_config(config_bytes.as_deref().unwrap_or(b""))?;
        if item_at(
            &document,
            "model_providers.deepseek.experimental_bearer_token",
        )
        .is_some_and(|item| !item.is_none())
        {
            return Err(RedactedError::new(
                ErrorCode::NeedsAttention,
                ConfigImpact::Unchanged,
                "检测到旧版明文 DeepSeek 凭据，无法创建安全快照。",
                "请先移除旧版明文凭据，再使用 codexhero 接入。",
            ));
        }
        Ok(ManagedConfigSnapshot {
            config_existed: config_bytes.is_some(),
            models_existed: models_bytes.is_some(),
            before: managed_values(&document),
            config_sha256: config_bytes.as_deref().map(sha256),
            models_sha256: models_bytes.as_deref().map(sha256),
            config_bytes,
            models_bytes,
        })
    }

    pub fn plan_apply(&self, helper_path: &Path) -> Result<ApplyPlan, RedactedError> {
        self.plan_apply_for_model(helper_path, DeepSeekModel::DEFAULT)
    }

    pub fn plan_apply_for_model(
        &self,
        helper_path: &Path,
        model: DeepSeekModel,
    ) -> Result<ApplyPlan, RedactedError> {
        if !helper_path.is_absolute() || !helper_path.is_file() {
            return Err(RedactedError::new(
                ErrorCode::PermissionDenied,
                ConfigImpact::Unchanged,
                "凭据 helper 不可用。",
                "请重新安装 codexhero。",
            ));
        }
        CompatibilityManifest::default().validate()?;
        let before = self.capture()?;
        let current = before.config_bytes.clone().unwrap_or_default();
        let mut document = parse_config(&current)?;
        assign(&mut document, "model", value(model.as_str()));
        assign(&mut document, "model_provider", value("deepseek"));
        assign(&mut document, "preferred_auth_method", value("apikey"));
        assign(&mut document, "forced_login_method", value("api"));
        assign(&mut document, "model_reasoning_effort", value("high"));
        assign(
            &mut document,
            "model_catalog_json",
            value(self.filesystem.models_path().to_string_lossy().to_string()),
        );
        // These top-level selectors and metadata overrides either redirect the
        // request away from DeepSeek or override the official model catalog.
        // They are managed fields so restore can present a three-way choice and
        // put each original value back exactly.
        for incompatible in [
            "profile",
            "oss_provider",
            "openai_base_url",
            "model_context_window",
            "model_auto_compact_token_limit",
            "model_auto_compact_token_limit_scope",
            "base_instructions",
            "model_instructions_file",
            "compact_prompt",
            "experimental_compact_prompt_file",
            "service_tier",
            "model_verbosity",
            "model_reasoning_summary",
            "plan_mode_reasoning_effort",
            "experimental_use_unified_exec_tool",
        ] {
            assign(&mut document, incompatible, Item::None);
        }
        assign(
            &mut document,
            "model_providers.deepseek.name",
            value("deepseek"),
        );
        assign(
            &mut document,
            "model_providers.deepseek.base_url",
            value("https://api.deepseek.com/"),
        );
        assign(
            &mut document,
            "model_providers.deepseek.wire_api",
            value("responses"),
        );
        for exclusive in [
            "model_providers.deepseek.env_key",
            "model_providers.deepseek.experimental_bearer_token",
            "model_providers.deepseek.requires_openai_auth",
        ] {
            assign(&mut document, exclusive, Item::None);
        }
        assign(
            &mut document,
            "model_providers.deepseek.auth.command",
            value(helper_path.to_string_lossy().to_string()),
        );
        assign(
            &mut document,
            "model_providers.deepseek.auth.args",
            value(Array::new()),
        );
        assign(
            &mut document,
            "model_providers.deepseek.auth.timeout_ms",
            value(5_000),
        );
        assign(
            &mut document,
            "model_providers.deepseek.auth.refresh_interval_ms",
            value(300_000),
        );
        let config_bytes = document.to_string().into_bytes();
        let models_bytes = OFFICIAL_MODELS_JSON.as_bytes().to_vec();
        let written = managed_values(&parse_config(&config_bytes)?);
        self.filesystem.prepare_write_directories()?;
        Ok(ApplyPlan {
            config_sha256: sha256(&config_bytes),
            models_sha256: sha256(&models_bytes),
            config_bytes,
            models_bytes,
            written,
            helper_path: helper_path.to_path_buf(),
            filesystem_identity: self.filesystem.identity()?,
            config_before_sha256: before.config_sha256,
            models_before_sha256: before.models_sha256,
        })
    }

    pub fn apply_models(&self, plan: &ApplyPlan) -> Result<(), RedactedError> {
        self.filesystem.verify_identity(&plan.filesystem_identity)?;
        NativeConfigFilesystem::atomic_write(
            &self.filesystem.models_path(),
            &plan.models_bytes,
            plan.models_before_sha256.as_deref(),
            || self.filesystem.verify_identity(&plan.filesystem_identity),
            || self.verify_plan_baseline(&plan.config_before_sha256, &plan.models_before_sha256),
        )
    }

    pub fn verify_plan_baseline(
        &self,
        expected_config_sha256: &Option<String>,
        expected_models_sha256: &Option<String>,
    ) -> Result<(), RedactedError> {
        let current = self.capture()?;
        if current.config_sha256 == *expected_config_sha256
            && current.models_sha256 == *expected_models_sha256
        {
            Ok(())
        } else {
            Err(RedactedError::new(
                ErrorCode::ExternalConflict,
                ConfigImpact::NeedsAttention,
                "Codex 配置在事务期间被其他程序修改。",
                "请检查冲突后重试。",
            ))
        }
    }

    pub fn apply_config(&self, plan: &ApplyPlan) -> Result<(), RedactedError> {
        self.filesystem.verify_identity(&plan.filesystem_identity)?;
        NativeConfigFilesystem::atomic_write(
            &self.filesystem.config_path(),
            &plan.config_bytes,
            plan.config_before_sha256.as_deref(),
            || self.filesystem.verify_identity(&plan.filesystem_identity),
            || {
                self.verify_plan_baseline(
                    &plan.config_before_sha256,
                    &Some(plan.models_sha256.clone()),
                )
            },
        )
    }

    pub fn apply(&self, helper_path: &Path) -> Result<ManagedConfigValues, RedactedError> {
        self.apply_for_model(helper_path, DeepSeekModel::DEFAULT)
    }

    pub fn apply_for_model(
        &self,
        helper_path: &Path,
        model: DeepSeekModel,
    ) -> Result<ManagedConfigValues, RedactedError> {
        let plan = self.plan_apply_for_model(helper_path, model)?;
        self.apply_models(&plan)?;
        self.apply_config(&plan)?;
        self.verify_for_model(&plan.helper_path, model)
    }

    pub fn verify(&self, helper_path: &Path) -> Result<ManagedConfigValues, RedactedError> {
        self.verify_for_model(helper_path, DeepSeekModel::DEFAULT)
    }

    pub fn verify_for_model(
        &self,
        helper_path: &Path,
        model: DeepSeekModel,
    ) -> Result<ManagedConfigValues, RedactedError> {
        if !helper_path.is_absolute() || !helper_path.is_file() {
            return Err(RedactedError::new(
                ErrorCode::PermissionDenied,
                ConfigImpact::NeedsAttention,
                "配置引用的凭据 helper 不可用。",
                "请重新安装 codexhero。",
            ));
        }
        let config = NativeConfigFilesystem::checked_read(&self.filesystem.config_path())?
            .ok_or_else(|| RedactedError::unchanged(ErrorCode::ConfigSyntax))?;
        let models = NativeConfigFilesystem::checked_read(&self.filesystem.models_path())?
            .ok_or_else(|| RedactedError::unchanged(ErrorCode::ModelUnavailable))?;
        if models != OFFICIAL_MODELS_JSON.as_bytes() {
            return Err(RedactedError::unchanged(ErrorCode::ModelUnavailable));
        }
        CompatibilityManifest::default().validate()?;
        let document = parse_config(&config)?;
        let values = managed_values(&document);
        let models_path = self.filesystem.models_path().to_string_lossy().into_owned();
        let helper = helper_path.to_string_lossy().into_owned();
        let expected = [
            ("model", model.as_str()),
            ("model_provider", "deepseek"),
            ("preferred_auth_method", "apikey"),
            ("forced_login_method", "api"),
            ("model_reasoning_effort", "high"),
            (
                "model_providers.deepseek.base_url",
                "https://api.deepseek.com/",
            ),
            ("model_providers.deepseek.wire_api", "responses"),
            ("model_catalog_json", models_path.as_str()),
            ("model_providers.deepseek.auth.command", helper.as_str()),
        ];
        if expected.iter().any(|(field, expected)| {
            item_at(&document, field).and_then(Item::as_str) != Some(*expected)
        }) {
            return Err(RedactedError::new(
                ErrorCode::ConfigSyntax,
                ConfigImpact::NeedsAttention,
                "写入后的配置复核失败。",
                "请停止自动操作并恢复配置。",
            ));
        }
        if item_at(&document, "model_providers.deepseek.name").and_then(Item::as_str)
            != Some("deepseek")
            || item_at(&document, "model_providers.deepseek.auth.timeout_ms")
                .and_then(Item::as_integer)
                != Some(5_000)
            || item_at(
                &document,
                "model_providers.deepseek.auth.refresh_interval_ms",
            )
            .and_then(Item::as_integer)
                != Some(300_000)
            || item_at(&document, "model_providers.deepseek.auth.args")
                .and_then(Item::as_array)
                .is_none_or(|args| !args.is_empty())
        {
            return Err(RedactedError::new(
                ErrorCode::ConfigSyntax,
                ConfigImpact::NeedsAttention,
                "写入后的认证配置复核失败。",
                "请停止自动操作并恢复配置。",
            ));
        }
        for exclusive in [
            "model_providers.deepseek.env_key",
            "model_providers.deepseek.experimental_bearer_token",
            "model_providers.deepseek.requires_openai_auth",
        ] {
            if values.fields.get(exclusive).is_some_and(Option::is_some) {
                return Err(RedactedError::new(
                    ErrorCode::ConfigSyntax,
                    ConfigImpact::NeedsAttention,
                    "检测到不安全的认证字段。",
                    "请立即恢复配置。",
                ));
            }
        }
        for incompatible in [
            "profile",
            "oss_provider",
            "openai_base_url",
            "model_context_window",
            "model_auto_compact_token_limit",
            "model_auto_compact_token_limit_scope",
            "base_instructions",
            "model_instructions_file",
            "compact_prompt",
            "experimental_compact_prompt_file",
            "service_tier",
            "model_verbosity",
            "model_reasoning_summary",
            "plan_mode_reasoning_effort",
            "experimental_use_unified_exec_tool",
        ] {
            if values.fields.get(incompatible).is_some_and(Option::is_some) {
                return Err(RedactedError::new(
                    ErrorCode::ConfigSyntax,
                    ConfigImpact::NeedsAttention,
                    "检测到会遮蔽 DeepSeek 官方模型目录的设置。",
                    "请恢复配置后重试。",
                ));
            }
        }
        Ok(values)
    }

    pub fn current_deepseek_model(&self) -> Result<Option<DeepSeekModel>, RedactedError> {
        let Some(config) = NativeConfigFilesystem::checked_read(&self.filesystem.config_path())?
        else {
            return Ok(None);
        };
        let document = parse_config(&config)?;
        Ok(item_at(&document, "model")
            .and_then(Item::as_str)
            .and_then(DeepSeekModel::from_config))
    }

    pub fn rollback(&self, snapshot: &ManagedConfigSnapshot) -> Result<(), RedactedError> {
        NativeConfigFilesystem::restore_file(
            &self.filesystem.config_path(),
            snapshot.config_existed,
            snapshot.config_bytes.as_deref(),
        )?;
        NativeConfigFilesystem::restore_file(
            &self.filesystem.models_path(),
            snapshot.models_existed,
            snapshot.models_bytes.as_deref(),
        )?;
        let current_config = NativeConfigFilesystem::checked_read(&self.filesystem.config_path())?;
        let current_models = NativeConfigFilesystem::checked_read(&self.filesystem.models_path())?;
        if current_config.as_deref().map(sha256) != snapshot.config_sha256
            || current_models.as_deref().map(sha256) != snapshot.models_sha256
        {
            return Err(RedactedError::new(
                ErrorCode::RollbackFailed,
                ConfigImpact::NeedsAttention,
                "无法验证配置已完整回滚。",
                "请停止自动操作并导出诊断。",
            ));
        }
        Ok(())
    }

    pub fn preview_restore(
        &self,
        snapshot: &ManagedConfigSnapshot,
        written: &ManagedConfigValues,
        written_config_sha256: Option<&str>,
        written_models_sha256: Option<&str>,
    ) -> Result<RestorePreview, RedactedError> {
        let current_snapshot = self.capture()?;
        let current = current_snapshot.before.clone();
        let fields = MANAGED_FIELDS
            .iter()
            .map(|field| {
                let before = snapshot.before.fields.get(*field).cloned().flatten();
                let written = written.fields.get(*field).cloned().flatten();
                let current = current.fields.get(*field).cloned().flatten();
                let conflict = current != written && current != before;
                RestoreField {
                    field: (*field).into(),
                    before,
                    written,
                    current,
                    conflict,
                }
            })
            .collect::<Vec<_>>();
        let mut change_categories = fields
            .iter()
            .filter(|field| field.conflict)
            .map(|field| restore_change_category(&field.field))
            .collect::<BTreeSet<_>>();
        let models_conflict = current_snapshot.models_sha256.as_deref() != written_models_sha256
            && current_snapshot.models_sha256 != snapshot.models_sha256;
        if models_conflict {
            change_categories.insert(RestoreChangeCategory::ModelCatalog);
        }
        let requires_confirmation = !change_categories.is_empty();
        let current_matches_written = current_snapshot.config_sha256.as_deref()
            == written_config_sha256
            && current_snapshot.models_sha256.as_deref() == written_models_sha256;
        let current_matches_snapshot = current_snapshot.config_sha256 == snapshot.config_sha256
            && current_snapshot.models_sha256 == snapshot.models_sha256;
        Ok(RestorePreview {
            fields,
            snapshot_valid: true,
            mode: if requires_confirmation {
                RestoreMode::ConfirmExternalChange
            } else {
                RestoreMode::Direct
            },
            requires_confirmation,
            configuration_protected: true,
            change_categories: change_categories.into_iter().collect(),
            exact_snapshot_available: current_matches_written || current_matches_snapshot,
        })
    }

    pub fn restore_all(
        &self,
        snapshot: &ManagedConfigSnapshot,
        written: &ManagedConfigValues,
        written_config_sha256: Option<&str>,
        written_models_sha256: Option<&str>,
    ) -> Result<RestorePreview, RedactedError> {
        let plan = self.plan_restore(
            snapshot,
            written,
            written_config_sha256,
            written_models_sha256,
        )?;
        self.apply_restore_config(&plan)?;
        self.apply_restore_models(&plan)?;
        self.verify_restore_plan(
            &plan,
            snapshot,
            written,
            written_config_sha256,
            written_models_sha256,
        )
    }

    pub fn plan_restore(
        &self,
        snapshot: &ManagedConfigSnapshot,
        written: &ManagedConfigValues,
        written_config_sha256: Option<&str>,
        written_models_sha256: Option<&str>,
    ) -> Result<RestorePlan, RedactedError> {
        let before = self.capture()?;
        let preview = self.preview_restore(
            snapshot,
            written,
            written_config_sha256,
            written_models_sha256,
        )?;
        let config = if preview.exact_snapshot_available {
            (snapshot.config_existed, snapshot.config_bytes.clone())
        } else {
            let mut document = parse_config(
                &NativeConfigFilesystem::checked_read(&self.filesystem.config_path())?
                    .unwrap_or_default(),
            )?;
            for field in &preview.fields {
                restore_item(&mut document, &field.field, field.before.as_deref())?;
            }
            (true, Some(document.to_string().into_bytes()))
        };
        let config_sha256 = config.1.as_deref().map(sha256);
        Ok(RestorePlan {
            config,
            models: (snapshot.models_existed, snapshot.models_bytes.clone()),
            config_sha256,
            models_sha256: snapshot.models_sha256.clone(),
            preview,
            filesystem_identity: self.filesystem.identity()?,
            config_before_sha256: before.config_sha256,
            models_before_sha256: before.models_sha256,
        })
    }

    pub fn apply_restore_config(&self, plan: &RestorePlan) -> Result<(), RedactedError> {
        self.filesystem.verify_identity(&plan.filesystem_identity)?;
        let verify_expected =
            || self.verify_plan_baseline(&plan.config_before_sha256, &plan.models_before_sha256);
        if plan.config.0 {
            NativeConfigFilesystem::atomic_write(
                &self.filesystem.config_path(),
                plan.config
                    .1
                    .as_deref()
                    .ok_or_else(|| RedactedError::unchanged(ErrorCode::SnapshotCorrupt))?,
                plan.config_before_sha256.as_deref(),
                || self.filesystem.verify_identity(&plan.filesystem_identity),
                verify_expected,
            )
        } else {
            verify_expected()?;
            if let Some(expected) = plan.config_before_sha256.as_deref() {
                NativeConfigFilesystem::atomic_delete(&self.filesystem.config_path(), expected)?;
            } else if NativeConfigFilesystem::checked_read(&self.filesystem.config_path())?
                .is_some()
            {
                return Err(external_write_conflict());
            }
            self.filesystem.verify_identity(&plan.filesystem_identity)
        }
    }

    pub fn apply_restore_models(&self, plan: &RestorePlan) -> Result<(), RedactedError> {
        let (existed, bytes) = &plan.models;
        self.filesystem.verify_identity(&plan.filesystem_identity)?;
        let verify_expected =
            || self.verify_plan_baseline(&plan.config_sha256, &plan.models_before_sha256);
        if *existed {
            NativeConfigFilesystem::atomic_write(
                &self.filesystem.models_path(),
                bytes
                    .as_deref()
                    .ok_or_else(|| RedactedError::unchanged(ErrorCode::SnapshotCorrupt))?,
                plan.models_before_sha256.as_deref(),
                || self.filesystem.verify_identity(&plan.filesystem_identity),
                verify_expected,
            )?;
        } else {
            verify_expected()?;
            self.filesystem.verify_identity(&plan.filesystem_identity)?;
            if let Some(expected) = plan.models_before_sha256.as_deref() {
                NativeConfigFilesystem::atomic_delete(&self.filesystem.models_path(), expected)?;
            } else if NativeConfigFilesystem::checked_read(&self.filesystem.models_path())?
                .is_some()
            {
                return Err(external_write_conflict());
            }
            self.filesystem.verify_identity(&plan.filesystem_identity)?;
        }
        Ok(())
    }

    pub fn verify_restore_plan(
        &self,
        plan: &RestorePlan,
        snapshot: &ManagedConfigSnapshot,
        written: &ManagedConfigValues,
        written_config_sha256: Option<&str>,
        written_models_sha256: Option<&str>,
    ) -> Result<RestorePreview, RedactedError> {
        let restored = self.capture()?;
        if restored.config_sha256 != plan.config_sha256
            || restored.models_sha256 != plan.models_sha256
        {
            return Err(RedactedError::new(
                ErrorCode::RollbackFailed,
                ConfigImpact::NeedsAttention,
                "恢复后的配置复核失败。",
                "请停止自动操作并导出诊断。",
            ));
        }
        let after = self.preview_restore(
            snapshot,
            written,
            written_config_sha256,
            written_models_sha256,
        )?;
        for field in &after.fields {
            if field.current != field.before {
                return Err(RedactedError::new(
                    ErrorCode::RollbackFailed,
                    ConfigImpact::NeedsAttention,
                    "恢复后的配置复核失败。",
                    "请停止自动操作并导出诊断。",
                ));
            }
        }
        Ok(after)
    }
}

fn restore_change_category(field: &str) -> RestoreChangeCategory {
    match field {
        "model" => RestoreChangeCategory::Model,
        "preferred_auth_method" | "forced_login_method" => RestoreChangeCategory::Authentication,
        "model_catalog_json" => RestoreChangeCategory::ModelCatalog,
        value if value.starts_with("model_providers.deepseek.auth") => {
            RestoreChangeCategory::Authentication
        }
        _ => RestoreChangeCategory::Provider,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn setup() -> (tempfile::TempDir, ConfigTransaction, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        fs::create_dir_all(&codex_home).unwrap();
        fs::create_dir_all(&data).unwrap();
        let helper = root.path().join("auth helper");
        File::create(&helper).unwrap().write_all(b"binary").unwrap();
        (
            root,
            ConfigTransaction::new(NativeConfigFilesystem::new(codex_home, data)),
            helper,
        )
    }

    #[cfg(windows)]
    #[test]
    fn rooted_windows_temp_path_is_checked_without_probing_drive_relative_prefix() {
        let root = tempfile::tempdir().unwrap();

        NativeConfigFilesystem::reject_unsafe_components(root.path()).unwrap();
    }

    #[test]
    fn apply_preserves_unmanaged_fields_and_uses_command_auth() {
        let (_root, transaction, helper) = setup();
        fs::write(
            transaction.filesystem.config_path(),
            "approval_policy = \"never\"\n[mcp_servers.keep]\ncommand = \"x\"\n",
        )
        .unwrap();
        transaction.apply(&helper).unwrap();
        let text = fs::read_to_string(transaction.filesystem.config_path()).unwrap();
        assert!(text.contains("approval_policy = \"never\""));
        assert!(text.contains("[mcp_servers.keep]"));
        let parsed: DocumentMut = text.parse().unwrap();
        assert_eq!(
            item_at(&parsed, "model_providers.deepseek.auth.command").and_then(Item::as_str),
            Some(helper.to_str().unwrap())
        );
        assert!(!text.contains("experimental_bearer_token"));
        assert!(!text.contains("auth.json"));
    }

    #[test]
    fn first_apply_creates_missing_config_and_models_directories() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("codex");
        let data = root.path().join("data");
        let helper = root.path().join("auth-helper");
        fs::write(&helper, b"binary").unwrap();
        let transaction = ConfigTransaction::new(NativeConfigFilesystem::new(
            codex_home.clone(),
            data.clone(),
        ));

        assert!(!codex_home.exists());
        assert!(!data.exists());
        transaction.apply(&helper).unwrap();

        assert!(codex_home.is_dir());
        assert!(data.is_dir());
        assert!(transaction.filesystem.config_path().is_file());
        assert!(transaction.filesystem.models_path().is_file());
    }

    #[test]
    fn selected_deepseek_model_is_written_and_verified_from_config() {
        let (_root, transaction, helper) = setup();

        transaction
            .apply_for_model(&helper, DeepSeekModel::Pro)
            .unwrap();

        let verified = transaction
            .verify_for_model(&helper, DeepSeekModel::Pro)
            .unwrap();
        assert_eq!(
            verified
                .fields
                .get("model")
                .and_then(|value| value.as_deref()),
            Some("\"deepseek-v4-pro\"")
        );
        assert_eq!(
            transaction.current_deepseek_model().unwrap(),
            Some(DeepSeekModel::Pro)
        );
    }

    #[test]
    fn apply_removes_official_script_conflicts_and_restore_puts_them_back() {
        let (_root, transaction, helper) = setup();
        fs::write(
            transaction.filesystem.config_path(),
            concat!(
                "profile = \"work\"\n",
                "openai_base_url = \"https://proxy.invalid\"\n",
                "model_context_window = 1234\n",
                "base_instructions = \"keep me for restore\"\n",
                "approval_policy = \"never\"\n",
                "[profiles.work]\n",
                "model = \"official\"\n",
            ),
        )
        .unwrap();
        let snapshot = transaction.capture().unwrap();
        let written = transaction.apply(&helper).unwrap();
        let applied_snapshot = transaction.capture().unwrap();
        let applied = fs::read_to_string(transaction.filesystem.config_path()).unwrap();
        assert!(!applied.contains("profile ="));
        assert!(!applied.contains("openai_base_url"));
        assert!(!applied.contains("model_context_window"));
        assert!(!applied.contains("base_instructions"));
        assert!(applied.contains("approval_policy = \"never\""));
        assert!(applied.contains("[profiles.work]"));

        transaction
            .restore_all(
                &snapshot,
                &written,
                applied_snapshot.config_sha256.as_deref(),
                applied_snapshot.models_sha256.as_deref(),
            )
            .unwrap();
        let restored = fs::read_to_string(transaction.filesystem.config_path()).unwrap();
        assert!(restored.contains("profile = \"work\""));
        assert!(restored.contains("openai_base_url = \"https://proxy.invalid\""));
        assert!(restored.contains("model_context_window = 1234"));
        assert!(restored.contains("base_instructions = \"keep me for restore\""));
    }

    #[test]
    fn restore_prunes_empty_deepseek_provider_tables() {
        let (_root, transaction, helper) = setup();
        fs::write(
            transaction.filesystem.config_path(),
            "approval_policy = \"never\"\n[model_providers.keep]\nname = \"Keep\"\n",
        )
        .unwrap();
        let snapshot = transaction.capture().unwrap();
        let written = transaction.apply(&helper).unwrap();
        let applied_snapshot = transaction.capture().unwrap();

        transaction
            .restore_all(
                &snapshot,
                &written,
                applied_snapshot.config_sha256.as_deref(),
                applied_snapshot.models_sha256.as_deref(),
            )
            .unwrap();

        let restored = fs::read_to_string(transaction.filesystem.config_path()).unwrap();
        let parsed: DocumentMut = restored.parse().unwrap();
        assert!(item_at(&parsed, "model_providers.deepseek").is_none());
        assert_eq!(
            item_at(&parsed, "model_providers.keep.name").and_then(Item::as_str),
            Some("Keep")
        );
        assert!(restored.contains("approval_policy = \"never\""));
    }

    #[test]
    fn restore_removes_the_model_providers_root_when_codexhero_created_it() {
        let (_root, transaction, helper) = setup();
        fs::write(
            transaction.filesystem.config_path(),
            "approval_policy = \"never\"\n",
        )
        .unwrap();
        let snapshot = transaction.capture().unwrap();
        let written = transaction.apply(&helper).unwrap();
        let applied_snapshot = transaction.capture().unwrap();

        transaction
            .restore_all(
                &snapshot,
                &written,
                applied_snapshot.config_sha256.as_deref(),
                applied_snapshot.models_sha256.as_deref(),
            )
            .unwrap();

        let restored = fs::read_to_string(transaction.filesystem.config_path()).unwrap();
        let parsed: DocumentMut = restored.parse().unwrap();
        assert!(item_at(&parsed, "model_providers").is_none());
        assert!(!restored.contains("deepseek"));
    }

    #[test]
    fn restore_preserves_unmanaged_deepseek_provider_values() {
        let (_root, transaction, helper) = setup();
        let snapshot = transaction.capture().unwrap();
        let written = transaction.apply(&helper).unwrap();
        let applied_snapshot = transaction.capture().unwrap();
        let mut changed: DocumentMut = fs::read_to_string(transaction.filesystem.config_path())
            .unwrap()
            .parse()
            .unwrap();
        changed["model_providers"]["deepseek"]["external_note"] = value("keep");
        fs::write(transaction.filesystem.config_path(), changed.to_string()).unwrap();
        transaction
            .restore_all(
                &snapshot,
                &written,
                applied_snapshot.config_sha256.as_deref(),
                applied_snapshot.models_sha256.as_deref(),
            )
            .unwrap();

        let restored: DocumentMut = fs::read_to_string(transaction.filesystem.config_path())
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(
            item_at(&restored, "model_providers.deepseek.external_note").and_then(Item::as_str),
            Some("keep")
        );
        assert!(item_at(&restored, "model_providers.deepseek.auth").is_none());
    }

    #[test]
    fn legacy_empty_provider_residual_is_repaired_without_false_conflicts() {
        let (_root, transaction, helper) = setup();
        fs::write(
            transaction.filesystem.config_path(),
            "approval_policy = \"never\"\n",
        )
        .unwrap();
        let snapshot = transaction.capture().unwrap();
        let written = transaction.apply(&helper).unwrap();
        let applied_snapshot = transaction.capture().unwrap();
        fs::write(
            transaction.filesystem.config_path(),
            "approval_policy = \"never\"\nmodel_providers = { deepseek = { auth = {} } }\n",
        )
        .unwrap();

        let preview = transaction
            .preview_restore(
                &snapshot,
                &written,
                applied_snapshot.config_sha256.as_deref(),
                applied_snapshot.models_sha256.as_deref(),
            )
            .unwrap();
        assert!(preview.fields.iter().all(|field| !field.conflict));

        transaction
            .restore_all(
                &snapshot,
                &written,
                applied_snapshot.config_sha256.as_deref(),
                applied_snapshot.models_sha256.as_deref(),
            )
            .unwrap();

        let restored = fs::read_to_string(transaction.filesystem.config_path()).unwrap();
        let parsed: DocumentMut = restored.parse().unwrap();
        assert!(item_at(&parsed, "model_providers").is_none());
        assert!(restored.contains("approval_policy = \"never\""));
    }

    #[test]
    fn rollback_restores_byte_exact_baseline() {
        let (_root, transaction, helper) = setup();
        let original = b"# user formatting\napproval_policy='never'\n";
        fs::write(transaction.filesystem.config_path(), original).unwrap();
        let snapshot = transaction.capture().unwrap();
        transaction.apply(&helper).unwrap();
        transaction.rollback(&snapshot).unwrap();
        assert_eq!(
            fs::read(transaction.filesystem.config_path()).unwrap(),
            original
        );
    }

    #[test]
    fn restore_preview_flags_external_changes() {
        let (_root, transaction, helper) = setup();
        fs::write(
            transaction.filesystem.config_path(),
            "model = \"official\"\n",
        )
        .unwrap();
        let snapshot = transaction.capture().unwrap();
        let written = transaction.apply(&helper).unwrap();
        let applied_snapshot = transaction.capture().unwrap();
        let mut changed: DocumentMut = fs::read_to_string(transaction.filesystem.config_path())
            .unwrap()
            .parse()
            .unwrap();
        changed["model"] = value("external");
        fs::write(transaction.filesystem.config_path(), changed.to_string()).unwrap();
        let preview = transaction
            .preview_restore(
                &snapshot,
                &written,
                applied_snapshot.config_sha256.as_deref(),
                applied_snapshot.models_sha256.as_deref(),
            )
            .unwrap();
        assert!(
            preview
                .fields
                .iter()
                .find(|field| field.field == "model")
                .unwrap()
                .conflict
        );
        transaction
            .restore_all(
                &snapshot,
                &written,
                applied_snapshot.config_sha256.as_deref(),
                applied_snapshot.models_sha256.as_deref(),
            )
            .unwrap();
        let restored: DocumentMut = fs::read_to_string(transaction.filesystem.config_path())
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(
            item_at(&restored, "model").and_then(Item::as_str),
            Some("official")
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlink_target_is_refused() {
        use std::os::unix::fs::symlink;
        let (_root, transaction, _helper) = setup();
        let outside = transaction.filesystem.codex_home.join("outside");
        fs::write(&outside, "model='safe'").unwrap();
        symlink(&outside, transaction.filesystem.config_path()).unwrap();
        assert_eq!(
            transaction.capture().unwrap_err().code,
            ErrorCode::PermissionDenied
        );
    }

    #[test]
    fn selected_model_catalog_restore_is_verified_byte_exact() {
        let (_root, transaction, helper) = setup();
        let original_models = br#"{"models":[{"slug":"user-model"}]}"#;
        fs::write(transaction.filesystem.models_path(), original_models).unwrap();
        let snapshot = transaction.capture().unwrap();
        let written = transaction.apply(&helper).unwrap();
        let applied_snapshot = transaction.capture().unwrap();

        transaction
            .restore_all(
                &snapshot,
                &written,
                applied_snapshot.config_sha256.as_deref(),
                applied_snapshot.models_sha256.as_deref(),
            )
            .unwrap();

        assert_eq!(
            fs::read(transaction.filesystem.models_path()).unwrap(),
            original_models
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_reparse_component_is_rejected() {
        use std::os::windows::fs::symlink_dir;

        let root = tempfile::tempdir().unwrap();
        let real = root.path().join("real");
        let redirected = root.path().join("redirected");
        fs::create_dir_all(&real).unwrap();
        if symlink_dir(&real, &redirected).is_err() {
            // Creating symlinks may require Developer Mode on older Windows hosts.
            return;
        }
        let transaction = ConfigTransaction::new(NativeConfigFilesystem::new(
            redirected.join("codex"),
            root.path().join("data"),
        ));
        assert_eq!(
            transaction.capture().unwrap_err().code,
            ErrorCode::PermissionDenied
        );
    }

    #[test]
    fn identity_swap_fault_before_persist_leaves_destination_unchanged() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("config.toml");
        fs::write(&target, b"before").unwrap();
        let checks = AtomicUsize::new(0);
        let error = NativeConfigFilesystem::atomic_write(
            &target,
            b"after",
            Some(&sha256(b"before")),
            || {
                if checks.fetch_add(1, Ordering::SeqCst) >= 1 {
                    Err(RedactedError::new(
                        ErrorCode::ExternalConflict,
                        ConfigImpact::NeedsAttention,
                        "fault injected identity swap",
                        "stop",
                    ))
                } else {
                    Ok(())
                }
            },
            || Ok(()),
        )
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::ExternalConflict);
        assert_eq!(fs::read(target).unwrap(), b"before");
    }
}
