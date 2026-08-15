#![forbid(unsafe_code)]

pub mod compatibility;
pub mod config;
pub mod credential;
pub mod detector;
pub mod domain;
pub mod journal;
pub mod ports;
pub mod preflight;
pub mod service;

pub use compatibility::{CompatibilityManifest, OFFICIAL_MODELS_JSON};
pub use config::{ConfigTransaction, NativeConfigFilesystem};
pub use credential::{CREDENTIAL_ACCOUNT, CREDENTIAL_SERVICE, SystemCredentialStore};
pub use detector::NativeCodexEnvironment;
pub use domain::*;
pub use journal::FileOperationJournal;
pub use preflight::DeepSeekResponsesValidator;
pub use service::{ConnectDeepSeek, RecoverDeepSeek, RestoreDeepSeek};
