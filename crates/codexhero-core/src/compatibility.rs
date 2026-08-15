use crate::{ConfigImpact, ErrorCode, RedactedError};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const OFFICIAL_MODELS_JSON: &str = include_str!("../resources/models.json");
pub const DEEPSEEK_CODEX_SETUP_URL: &str =
    "https://cdn.deepseek.com/api-docs/codex-deepseek-setup-en.sh";
pub const DEEPSEEK_CODEX_SETUP_VERSION: &str = "1.1.0";
pub const OFFICIAL_MODELS_SHA256: &str =
    "b459a6e438d6a9939d01fd0dbb4693f165ed732bc8e4fd58d7145d9d94bd49a4";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompatibilityManifest {
    pub base_url: String,
    pub default_model: String,
    pub wire_api: String,
    pub minimum_codex_version: Version,
    pub setup_script_url: String,
    pub setup_script_version: String,
    pub models_sha256: String,
    pub checked_at: String,
}

impl Default for CompatibilityManifest {
    fn default() -> Self {
        Self {
            base_url: "https://api.deepseek.com/".into(),
            default_model: "deepseek-v4-flash".into(),
            wire_api: "responses".into(),
            minimum_codex_version: Version::new(0, 144, 0),
            setup_script_url: DEEPSEEK_CODEX_SETUP_URL.into(),
            setup_script_version: DEEPSEEK_CODEX_SETUP_VERSION.into(),
            models_sha256: OFFICIAL_MODELS_SHA256.into(),
            checked_at: "2026-08-13".into(),
        }
    }
}

impl CompatibilityManifest {
    pub fn validate(&self) -> Result<(), RedactedError> {
        if self != &Self::default() {
            return Err(RedactedError::new(
                ErrorCode::ModelUnavailable,
                ConfigImpact::Unchanged,
                "内部兼容清单不匹配。",
                "请更新 codexhero 后重试。",
            ));
        }
        if hex::encode(Sha256::digest(OFFICIAL_MODELS_JSON.as_bytes())) != OFFICIAL_MODELS_SHA256 {
            return Err(RedactedError::new(
                ErrorCode::ModelUnavailable,
                ConfigImpact::Unchanged,
                "内置模型目录与已核验的 DeepSeek 官方脚本不一致。",
                "请重新安装 codexhero。",
            ));
        }
        let root: Value = serde_json::from_str(OFFICIAL_MODELS_JSON).map_err(|_| {
            RedactedError::new(
                ErrorCode::SnapshotCorrupt,
                ConfigImpact::Unchanged,
                "内置模型目录损坏。",
                "请重新安装 codexhero。",
            )
        })?;
        let models = root
            .get("models")
            .and_then(Value::as_array)
            .ok_or_else(|| RedactedError::unchanged(ErrorCode::ModelUnavailable))?;
        for slug in ["deepseek-v4-flash", "deepseek-v4-pro"] {
            let model = models
                .iter()
                .find(|model| model.get("slug").and_then(Value::as_str) == Some(slug))
                .ok_or_else(|| RedactedError::unchanged(ErrorCode::ModelUnavailable))?;
            let efforts: Vec<_> = model
                .get("supported_reasoning_levels")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|entry| entry.get("effort").and_then(Value::as_str))
                .collect();
            let valid = model.get("context_window").and_then(Value::as_u64) == Some(1_048_576)
                && model.get("minimal_client_version").and_then(Value::as_str) == Some("0.144.0")
                && model.get("multi_agent_version").and_then(Value::as_str) == Some("v2")
                && model.get("apply_patch_tool_type").and_then(Value::as_str) == Some("freeform")
                && model.get("web_search_tool_type").and_then(Value::as_str) == Some("text")
                && model
                    .get("supports_parallel_tool_calls")
                    .and_then(Value::as_bool)
                    == Some(true)
                && model.get("prefer_websockets").and_then(Value::as_bool) == Some(false)
                && ["low", "high", "max"]
                    .iter()
                    .all(|effort| efforts.contains(effort));
            if !valid {
                return Err(RedactedError::unchanged(ErrorCode::ModelUnavailable));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bundled_catalog_is_complete_and_pinned() {
        CompatibilityManifest::default().validate().unwrap();
        assert!(
            OFFICIAL_MODELS_JSON.len() > 70_000,
            "partial catalogs are forbidden"
        );
    }
}
