use crate::{
    ConfigImpact, DeepSeekModel, ErrorCode, RedactedError, SecretKey, ports::DeepSeekValidator,
};
use async_trait::async_trait;
use reqwest::{Client, StatusCode};
use serde_json::json;
use std::time::Duration;

pub const DEEPSEEK_BASE_URL: &str = "https://api.deepseek.com/";
pub const DEFAULT_MODEL: &str = "deepseek-v4-flash";

#[derive(Debug, Clone)]
pub struct DeepSeekResponsesValidator {
    client: Client,
    endpoint: String,
}

impl DeepSeekResponsesValidator {
    pub fn new() -> Result<Self, RedactedError> {
        Self::with_endpoint(DEEPSEEK_BASE_URL)
    }

    pub fn with_endpoint(base_url: &str) -> Result<Self, RedactedError> {
        let endpoint = format!("{}/responses", base_url.trim_end_matches('/'));
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|_| RedactedError::unchanged(ErrorCode::NetworkUnreachable))?;
        Ok(Self { client, endpoint })
    }

    pub fn classify_status(status: StatusCode, body: &str) -> RedactedError {
        let lowercase = body.to_ascii_lowercase();
        let code = match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => ErrorCode::InvalidApiKey,
            StatusCode::PAYMENT_REQUIRED => ErrorCode::QuotaExceeded,
            StatusCode::TOO_MANY_REQUESTS
                if lowercase.contains("quota") || lowercase.contains("balance") =>
            {
                ErrorCode::QuotaExceeded
            }
            StatusCode::TOO_MANY_REQUESTS => ErrorCode::RateLimited,
            StatusCode::NOT_FOUND | StatusCode::BAD_REQUEST if lowercase.contains("model") => {
                ErrorCode::ModelUnavailable
            }
            status if status.is_server_error() => ErrorCode::DeepSeekUnavailable,
            _ => ErrorCode::DeepSeekUnavailable,
        };
        let (message, action) = match code {
            ErrorCode::InvalidApiKey => ("DeepSeek API Key 无效。", "请替换 API Key 后重试。"),
            ErrorCode::QuotaExceeded => ("DeepSeek 账户额度不足。", "请充值或检查账户额度后重试。"),
            ErrorCode::RateLimited => ("DeepSeek 请求过于频繁。", "请稍后重试。"),
            ErrorCode::ModelUnavailable => ("DeepSeek 当前无法使用目标模型。", "请稍后重试。"),
            _ => ("DeepSeek 服务暂时不可用。", "请稍后重试。"),
        };
        RedactedError::new(code, ConfigImpact::Unchanged, message, action)
    }

    async fn validate_selected_model(
        &self,
        key: &SecretKey,
        model: DeepSeekModel,
    ) -> Result<(), RedactedError> {
        let token = std::str::from_utf8(key.expose())
            .map_err(|_| RedactedError::unchanged(ErrorCode::InvalidApiKey))?;
        let response = self
            .client
            .post(&self.endpoint)
            .bearer_auth(token)
            .json(&json!({
                "model": model.as_str(),
                "input": "Reply with OK.",
                "max_output_tokens": 1,
                "stream": false
            }))
            .send()
            .await
            .map_err(|error| {
                let code = if error.is_timeout() || error.is_connect() {
                    ErrorCode::NetworkUnreachable
                } else {
                    ErrorCode::DeepSeekUnavailable
                };
                RedactedError::new(
                    code,
                    ConfigImpact::Unchanged,
                    "无法连接 DeepSeek。",
                    "请检查网络后重试。",
                )
            })?;
        if response.status().is_success() {
            return Ok(());
        }
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        Err(Self::classify_status(status, &body))
    }
}

#[async_trait]
impl DeepSeekValidator for DeepSeekResponsesValidator {
    async fn validate(&self, key: &SecretKey) -> Result<(), RedactedError> {
        self.validate_selected_model(key, DeepSeekModel::DEFAULT)
            .await
    }

    async fn validate_model(
        &self,
        key: &SecretKey,
        model: DeepSeekModel,
    ) -> Result<(), RedactedError> {
        self.validate_selected_model(key, model).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maps_preflight_failures_without_reflecting_body() {
        let key = "unit-test-secret-never-reflect";
        let cases = [
            (StatusCode::UNAUTHORIZED, ErrorCode::InvalidApiKey),
            (StatusCode::PAYMENT_REQUIRED, ErrorCode::QuotaExceeded),
            (StatusCode::TOO_MANY_REQUESTS, ErrorCode::RateLimited),
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                ErrorCode::DeepSeekUnavailable,
            ),
        ];
        for (status, expected) in cases {
            let error = DeepSeekResponsesValidator::classify_status(status, key);
            assert_eq!(error.code, expected);
            assert!(!format!("{error:?}").contains(key));
        }
    }
}
