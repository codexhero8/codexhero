use crate::{
    CodexInstallation, CodexReadEvidence, ConfigImpact, DeepSeekModel, ErrorCode, RedactedError,
    ports::CodexEnvironment,
};
use async_trait::async_trait;
use semver::Version;
use std::{
    collections::HashSet,
    env,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{process::Command, time::timeout};
use toml_edit::DocumentMut;

pub const MIN_CODEX_VERSION: &str = "0.144.0";
const VERSION_CHECK_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone)]
pub struct NativeCodexEnvironment {
    codex_home: PathBuf,
}

impl NativeCodexEnvironment {
    pub fn new(codex_home: PathBuf) -> Self {
        Self { codex_home }
    }

    pub fn from_user_home() -> Result<Self, RedactedError> {
        let home = env::var_os("HOME")
            .or_else(|| env::var_os("USERPROFILE"))
            .ok_or_else(|| RedactedError::unchanged(ErrorCode::CodexNotInstalled))?;
        Ok(Self::new(PathBuf::from(home).join(".codex")))
    }

    fn candidates(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        if let Some(path) = env::var_os("PATH") {
            for directory in env::split_paths(&path) {
                paths.push(directory.join(if cfg!(windows) { "codex.exe" } else { "codex" }));
            }
        }
        #[cfg(target_os = "macos")]
        {
            let home = env::var_os("HOME").map(PathBuf::from);
            paths.extend(Self::macos_candidates(home.as_deref()));
        }
        #[cfg(target_os = "windows")]
        {
            let local = env::var_os("LOCALAPPDATA").map(PathBuf::from);
            let program_files = env::var_os("ProgramFiles").map(PathBuf::from);
            let program_files_x86 = env::var_os("ProgramFiles(x86)").map(PathBuf::from);
            paths.extend(Self::windows_candidates(
                local.as_deref(),
                program_files.as_deref(),
                program_files_x86.as_deref(),
            ));
        }
        let mut seen = HashSet::new();
        paths.retain(|path| seen.insert(path.clone()));
        paths
    }

    #[cfg(target_os = "macos")]
    fn macos_candidates(home: Option<&Path>) -> Vec<PathBuf> {
        let mut paths = vec![
            PathBuf::from("/opt/homebrew/bin/codex"),
            PathBuf::from("/usr/local/bin/codex"),
        ];
        let mut application_roots = vec![PathBuf::from("/Applications")];
        if let Some(home) = home {
            application_roots.push(home.join("Applications"));
        }
        for root in application_roots {
            paths.push(root.join("Codex.app/Contents/MacOS/Codex"));
            paths.push(root.join("ChatGPT.app/Contents/Resources/codex"));
        }
        paths
    }

    #[cfg(any(target_os = "windows", test))]
    fn windows_candidates(
        local_appdata: Option<&Path>,
        program_files: Option<&Path>,
        program_files_x86: Option<&Path>,
    ) -> Vec<PathBuf> {
        let mut roots = Vec::new();
        if let Some(local) = local_appdata {
            roots.push(local.join("Programs"));
            roots.push(local.to_path_buf());
            roots.push(local.join("OpenAI"));
        }
        roots.extend(program_files.into_iter().map(Path::to_path_buf));
        roots.extend(program_files_x86.into_iter().map(Path::to_path_buf));

        let mut paths = Vec::new();
        for root in roots {
            for product in ["Codex", "ChatGPT"] {
                let app_root = root.join(product);
                paths.push(app_root.join("codex.exe"));
                paths.push(app_root.join("resources").join("codex.exe"));
            }
        }
        paths
    }

    pub fn parse_version(output: &str) -> Option<Version> {
        output
            .split_whitespace()
            .find_map(|part| Version::parse(part.trim_start_matches('v')).ok())
    }

    fn host_process_name(executable: &Path) -> &'static str {
        let normalized = executable
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase();
        if normalized.contains("/chatgpt.app/") || normalized.contains("/chatgpt/") {
            "ChatGPT"
        } else {
            "Codex"
        }
    }

    async fn is_running(&self, executable: &Path) -> bool {
        #[cfg(target_os = "macos")]
        {
            let mut c = Command::new("pgrep");
            c.args(["-x", Self::host_process_name(executable)]);
            c.stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await
                .map(|status| status.success())
                .unwrap_or(false)
        }
        #[cfg(target_os = "windows")]
        {
            let image_name = format!("{}.exe", Self::host_process_name(executable));
            let image_filter = format!("IMAGENAME eq {image_name}");
            let mut c = Command::new("tasklist");
            c.args(["/FI", image_filter.as_str(), "/NH"]);
            let Ok(output) = c.output().await else {
                return false;
            };
            output.status.success()
                && String::from_utf8_lossy(&output.stdout)
                    .to_ascii_lowercase()
                    .contains(&image_name.to_ascii_lowercase())
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = executable;
            false
        }
    }

    async fn detect_candidates(
        &self,
        candidates: impl IntoIterator<Item = PathBuf>,
    ) -> Result<CodexInstallation, RedactedError> {
        self.detect_candidates_with_timeout(candidates, VERSION_CHECK_TIMEOUT)
            .await
    }

    async fn detect_candidates_with_timeout(
        &self,
        candidates: impl IntoIterator<Item = PathBuf>,
        version_timeout: Duration,
    ) -> Result<CodexInstallation, RedactedError> {
        let minimum = Version::parse(MIN_CODEX_VERSION).expect("valid minimum version");
        let mut found_outdated = false;
        for executable in candidates {
            if !executable.is_file() {
                continue;
            }
            let mut command = Command::new(&executable);
            command.arg("--version").kill_on_drop(true);
            let Ok(result) = timeout(version_timeout, command.output()).await else {
                continue;
            };
            let Ok(output) = result else {
                continue;
            };
            if !output.status.success() {
                continue;
            }
            let combined = format!(
                "{} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            let Some(version) = Self::parse_version(&combined) else {
                continue;
            };
            if version < minimum {
                found_outdated = true;
                continue;
            }
            return Ok(CodexInstallation {
                running: self.is_running(&executable).await,
                executable,
                version,
                codex_home: self.codex_home.clone(),
            });
        }
        Err(RedactedError::unchanged(if found_outdated {
            ErrorCode::CodexVersionTooOld
        } else {
            ErrorCode::CodexNotInstalled
        }))
    }
}

#[async_trait]
impl CodexEnvironment for NativeCodexEnvironment {
    async fn detect(&self) -> Result<CodexInstallation, RedactedError> {
        self.detect_candidates(self.candidates()).await
    }

    async fn verify_loaded(&self, executable: &Path) -> Result<CodexReadEvidence, RedactedError> {
        let output = Command::new(executable)
            .env("CODEX_HOME", &self.codex_home)
            .args(["debug", "models"])
            .output()
            .await
            .map_err(|_| RedactedError::unchanged(ErrorCode::CodexLaunchFailed))?;
        let combined = format!(
            "{} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        if !output.status.success()
            || !combined.contains("deepseek-v4-flash")
            || !combined.contains("deepseek-v4-pro")
        {
            return Err(RedactedError::new(
                ErrorCode::ModelUnavailable,
                ConfigImpact::NeedsAttention,
                "Codex 未能读取 DeepSeek 模型目录。",
                "请停止自动操作并恢复配置。",
            ));
        }
        let config =
            std::fs::read_to_string(self.codex_home.join("config.toml")).map_err(|_| {
                RedactedError::new(
                    ErrorCode::ConfigSyntax,
                    ConfigImpact::NeedsAttention,
                    "Codex 当前模型配置无法读取。",
                    "请停止自动操作并恢复配置。",
                )
            })?;
        let document = config.parse::<DocumentMut>().map_err(|_| {
            RedactedError::new(
                ErrorCode::ConfigSyntax,
                ConfigImpact::NeedsAttention,
                "Codex 当前模型配置无法解析。",
                "请停止自动操作并恢复配置。",
            )
        })?;
        let model = document
            .get("model")
            .and_then(|item| item.as_str())
            .and_then(DeepSeekModel::from_config)
            .ok_or_else(|| {
                RedactedError::new(
                    ErrorCode::ConfigSyntax,
                    ConfigImpact::NeedsAttention,
                    "Codex 当前模型不是受支持的 DeepSeek 模型。",
                    "请停止自动操作并恢复配置。",
                )
            })?;
        Ok(CodexReadEvidence {
            method: "codex debug models".into(),
            provider: "deepseek".into(),
            model: model.as_str().into(),
            catalog_loaded: true,
        })
    }

    async fn launch(&self, executable: &Path) -> Result<(), RedactedError> {
        Command::new(executable)
            .env("CODEX_HOME", &self.codex_home)
            .arg("app")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|_| {
                RedactedError::new(
                    ErrorCode::CodexLaunchFailed,
                    ConfigImpact::Unchanged,
                    "无法启动 Codex。",
                    "请确认 Codex 可正常启动后重试。",
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn executable_script(root: &Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let path = root.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        path
    }

    #[test]
    fn parses_cli_version_without_assuming_prefix() {
        assert_eq!(
            NativeCodexEnvironment::parse_version("codex-cli 0.144.0"),
            Some(Version::new(0, 144, 0))
        );
        assert_eq!(
            NativeCodexEnvironment::parse_version("Codex v1.2.3"),
            Some(Version::new(1, 2, 3))
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn includes_official_mac_clients_from_system_and_user_applications() {
        let candidates =
            NativeCodexEnvironment::macos_candidates(Some(Path::new("/tmp/codexhero-test-user")));
        assert!(candidates.contains(&PathBuf::from(
            "/Applications/ChatGPT.app/Contents/Resources/codex"
        )));
        assert!(candidates.contains(&PathBuf::from(
            "/Applications/Codex.app/Contents/MacOS/Codex"
        )));
        assert!(candidates.contains(&PathBuf::from(
            "/tmp/codexhero-test-user/Applications/ChatGPT.app/Contents/Resources/codex"
        )));
        assert!(candidates.contains(&PathBuf::from(
            "/tmp/codexhero-test-user/Applications/Codex.app/Contents/MacOS/Codex"
        )));
    }

    #[test]
    fn includes_official_windows_clients_from_bounded_install_roots() {
        let candidates = NativeCodexEnvironment::windows_candidates(
            Some(Path::new(r"C:\CodexHeroTest\AppData\Local")),
            Some(Path::new(r"C:\Program Files")),
            Some(Path::new(r"C:\Program Files (x86)")),
        );
        let normalized = candidates
            .iter()
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .collect::<Vec<_>>();
        for expected in [
            "C:/CodexHeroTest/AppData/Local/Programs/ChatGPT/resources/codex.exe",
            "C:/CodexHeroTest/AppData/Local/Programs/Codex/resources/codex.exe",
            "C:/Program Files/ChatGPT/resources/codex.exe",
            "C:/Program Files/Codex/resources/codex.exe",
        ] {
            assert!(normalized.iter().any(|candidate| candidate == expected));
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn falls_back_to_a_compatible_candidate_when_an_older_cli_exists() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join(".codex");
        let old_cli = executable_script(root.path(), "old-codex", "printf 'codex-cli 0.143.0\\n'");
        let current_cli = executable_script(
            root.path(),
            "current-codex",
            "printf 'codex-cli 0.147.0\\n'",
        );

        let environment = NativeCodexEnvironment::new(codex_home);
        let installation = environment
            .detect_candidates_with_timeout(
                vec![old_cli, current_cli.clone()],
                std::time::Duration::from_secs(3),
            )
            .await
            .unwrap();

        assert_eq!(installation.executable, current_cli);
        assert_eq!(installation.version, Version::new(0, 147, 0));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn detection_does_not_require_or_create_codex_home() {
        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("missing-codex-home");
        let cli = executable_script(root.path(), "codex", "printf 'codex-cli 0.147.0\\n'");
        let environment = NativeCodexEnvironment::new(codex_home.clone());

        let installation = environment
            .detect_candidates_with_timeout(vec![cli.clone()], std::time::Duration::from_secs(3))
            .await
            .unwrap();

        assert_eq!(installation.executable, cli);
        assert!(!codex_home.exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn skips_failed_malformed_and_timed_out_candidates() {
        let root = tempfile::tempdir().unwrap();
        let failed = executable_script(
            root.path(),
            "failed-codex",
            "printf 'codex-cli 9.9.9\\n' >&2; exit 23",
        );
        let malformed =
            executable_script(root.path(), "malformed-codex", "printf 'not-a-version\\n'");
        let stalled = executable_script(root.path(), "stalled-codex", "exec sleep 5");
        let current = executable_script(
            root.path(),
            "current-codex",
            "printf 'codex-cli 0.147.0\\n'",
        );
        let environment = NativeCodexEnvironment::new(root.path().join(".codex"));

        let installation = environment
            .detect_candidates_with_timeout(
                vec![failed, malformed, stalled, current.clone()],
                std::time::Duration::from_secs(3),
            )
            .await
            .unwrap();

        assert_eq!(installation.executable, current);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn distinguishes_only_outdated_candidates_from_no_valid_candidate() {
        let root = tempfile::tempdir().unwrap();
        let old = executable_script(root.path(), "old-codex", "printf 'codex-cli 0.143.0\\n'");
        let broken = executable_script(root.path(), "broken-codex", "exit 2");
        let environment = NativeCodexEnvironment::new(root.path().join(".codex"));

        let outdated = environment
            .detect_candidates_with_timeout(vec![old], std::time::Duration::from_secs(3))
            .await
            .unwrap_err();
        let missing = environment
            .detect_candidates_with_timeout(vec![broken], std::time::Duration::from_secs(3))
            .await
            .unwrap_err();

        assert_eq!(outdated.code, ErrorCode::CodexVersionTooOld);
        assert_eq!(missing.code, ErrorCode::CodexNotInstalled);
    }

    #[test]
    fn selects_the_host_process_from_the_official_client_path() {
        assert_eq!(
            NativeCodexEnvironment::host_process_name(Path::new(
                "/Applications/ChatGPT.app/Contents/Resources/codex"
            )),
            "ChatGPT"
        );
        assert_eq!(
            NativeCodexEnvironment::host_process_name(Path::new(
                "/Applications/Codex.app/Contents/MacOS/Codex"
            )),
            "Codex"
        );
        assert_eq!(
            NativeCodexEnvironment::host_process_name(Path::new(
                r"C:\CodexHeroTest\AppData\Local\Programs\ChatGPT\resources\codex.exe"
            )),
            "ChatGPT"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn verification_uses_the_managed_codex_home() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let codex_home = root.path().join("isolated-codex-home");
        std::fs::create_dir(&codex_home).unwrap();
        std::fs::write(
            codex_home.join("config.toml"),
            "model = \"deepseek-v4-flash\"\n",
        )
        .unwrap();
        let fake_codex = root.path().join("codex");
        std::fs::write(
            &fake_codex,
            format!(
                "#!/bin/sh\n[ \"$CODEX_HOME\" = '{}' ] || exit 17\nprintf '%s\\n' deepseek-v4-flash deepseek-v4-pro\n",
                codex_home.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&fake_codex, std::fs::Permissions::from_mode(0o700)).unwrap();

        let environment = NativeCodexEnvironment::new(codex_home);
        let evidence = environment.verify_loaded(&fake_codex).await.unwrap();
        assert_eq!(evidence.provider, "deepseek");
        assert_eq!(evidence.model, "deepseek-v4-flash");
    }
}
