use crate::{
    ConfigImpact, ErrorCode, RedactedError, SecretKey,
    ports::{CredentialReplacementStatus, SecureCredentialStore},
};
use async_trait::async_trait;
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{process::Command, time::timeout};
use zeroize::Zeroize;

pub const CREDENTIAL_SERVICE: &str = "com.codexhero.desktop.deepseek";
pub const CREDENTIAL_ACCOUNT: &str = "api-key";
const ROLLBACK_CREDENTIAL_ACCOUNT_PREFIX: &str = "api-key-rollback-";
const ROLLBACK_MARKER_ACCOUNT_PREFIX: &str = "api-key-rollback-marker-";

fn rollback_account(operation_id: uuid::Uuid) -> String {
    format!("{ROLLBACK_CREDENTIAL_ACCOUNT_PREFIX}{operation_id}")
}

fn rollback_marker_account(operation_id: uuid::Uuid) -> String {
    format!("{ROLLBACK_MARKER_ACCOUNT_PREFIX}{operation_id}")
}

#[derive(Debug, Clone, Default)]
pub struct SystemCredentialStore {
    trusted_helper: Option<PathBuf>,
}

impl SystemCredentialStore {
    pub fn with_trusted_helper(path: impl Into<PathBuf>) -> Self {
        Self {
            trusted_helper: Some(path.into()),
        }
    }

    fn trusted_helper(&self) -> Result<&Path, RedactedError> {
        self.trusted_helper.as_deref().ok_or_else(|| {
            RedactedError::new(
                ErrorCode::SecureStoreUnavailable,
                ConfigImpact::Unchanged,
                "凭据 helper 的可信路径尚未建立。",
                "请重新安装 codexhero。",
            )
        })
    }

    #[cfg(target_os = "windows")]
    fn entry_for(&self, account: &str) -> Result<keyring::Entry, RedactedError> {
        keyring::Entry::new(CREDENTIAL_SERVICE, account).map_err(map_keyring)
    }

    #[cfg(target_os = "windows")]
    fn entry(&self) -> Result<keyring::Entry, RedactedError> {
        self.entry_for(CREDENTIAL_ACCOUNT)
    }

    #[cfg(target_os = "windows")]
    fn rollback_entry(&self, operation_id: uuid::Uuid) -> Result<keyring::Entry, RedactedError> {
        self.entry_for(&rollback_account(operation_id))
    }

    #[cfg(target_os = "windows")]
    fn rollback_marker_entry(
        &self,
        operation_id: uuid::Uuid,
    ) -> Result<keyring::Entry, RedactedError> {
        self.entry_for(&rollback_marker_account(operation_id))
    }
}

fn unavailable() -> RedactedError {
    RedactedError::new(
        ErrorCode::SecureStoreUnavailable,
        ConfigImpact::Unchanged,
        "系统安全存储不可用。",
        "请解锁系统凭据存储后重试。",
    )
}

#[cfg(target_os = "macos")]
fn map_macos(_: codexhero_macos_keychain::MacKeychainError) -> RedactedError {
    unavailable()
}

#[cfg(target_os = "macos")]
fn macos_get(
    account: &str,
) -> Result<zeroize::Zeroizing<Vec<u8>>, codexhero_macos_keychain::MacKeychainError> {
    codexhero_macos_keychain::get(CREDENTIAL_SERVICE, account)
}

#[cfg(target_os = "macos")]
fn macos_put(
    store: &SystemCredentialStore,
    account: &str,
    value: &[u8],
) -> Result<(), RedactedError> {
    codexhero_macos_keychain::put(CREDENTIAL_SERVICE, account, value, store.trusted_helper()?)
        .map_err(map_macos)
}

#[cfg(target_os = "macos")]
fn macos_delete(account: &str) -> Result<(), RedactedError> {
    codexhero_macos_keychain::delete(CREDENTIAL_SERVICE, account).map_err(map_macos)
}

#[cfg(target_os = "windows")]
fn delete_if_present(entry: &keyring::Entry) -> Result<(), RedactedError> {
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(map_keyring(error)),
    }
}

#[cfg(target_os = "windows")]
fn map_keyring(_: keyring::Error) -> RedactedError {
    unavailable()
}

#[async_trait]
impl SecureCredentialStore for SystemCredentialStore {
    async fn put(&self, key: &SecretKey) -> Result<(), RedactedError> {
        #[cfg(target_os = "macos")]
        return macos_put(self, CREDENTIAL_ACCOUNT, key.expose());

        #[cfg(target_os = "windows")]
        {
            let value = std::str::from_utf8(key.expose())
                .map_err(|_| RedactedError::unchanged(ErrorCode::InvalidApiKey))?;
            return self.entry()?.set_password(value).map_err(map_keyring);
        }

        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        Err(unavailable())
    }

    async fn verify_helper_access(&self, expected: &SecretKey) -> Result<(), RedactedError> {
        let helper = self.trusted_helper()?;
        let mut command = Command::new(helper);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let output = timeout(Duration::from_secs(10), command.output())
            .await
            .map_err(|_| unavailable())?
            .map_err(|_| unavailable())?;
        let mut stdout = output.stdout;
        let verified = output.status.success() && stdout.as_slice() == expected.expose();
        stdout.zeroize();
        if verified { Ok(()) } else { Err(unavailable()) }
    }

    async fn exists(&self) -> Result<bool, RedactedError> {
        #[cfg(target_os = "macos")]
        return match macos_get(CREDENTIAL_ACCOUNT) {
            Ok(_) => Ok(true),
            Err(codexhero_macos_keychain::MacKeychainError::NotFound) => Ok(false),
            Err(error) => Err(map_macos(error)),
        };

        #[cfg(target_os = "windows")]
        {
            return match self.entry()?.get_password() {
                Ok(mut value) => {
                    use zeroize::Zeroize;
                    value.zeroize();
                    Ok(true)
                }
                Err(keyring::Error::NoEntry) => Ok(false),
                Err(error) => Err(map_keyring(error)),
            };
        }

        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        Ok(false)
    }

    async fn read_for_helper(&self) -> Result<SecretKey, RedactedError> {
        #[cfg(target_os = "macos")]
        return SecretKey::new(macos_get(CREDENTIAL_ACCOUNT).map_err(map_macos)?.to_vec());

        #[cfg(target_os = "windows")]
        {
            let mut value = self.entry()?.get_password().map_err(map_keyring)?;
            let secret = SecretKey::new(value.as_bytes().to_vec());
            use zeroize::Zeroize;
            value.zeroize();
            return secret;
        }

        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        Err(unavailable())
    }

    async fn delete(&self) -> Result<(), RedactedError> {
        #[cfg(target_os = "macos")]
        return macos_delete(CREDENTIAL_ACCOUNT);

        #[cfg(target_os = "windows")]
        return delete_if_present(&self.entry()?);

        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        Ok(())
    }

    async fn prepare_replacement(&self, operation_id: uuid::Uuid) -> Result<bool, RedactedError> {
        #[cfg(target_os = "macos")]
        {
            let marker_account = rollback_marker_account(operation_id);
            match macos_get(&marker_account) {
                Ok(marker) if marker.as_slice() == b"present" => return Ok(true),
                Ok(marker) if marker.as_slice() == b"absent" => return Ok(false),
                Ok(_) => return Err(unavailable()),
                Err(codexhero_macos_keychain::MacKeychainError::NotFound) => {}
                Err(error) => return Err(map_macos(error)),
            }
            let backup_account = rollback_account(operation_id);
            return match macos_get(CREDENTIAL_ACCOUNT) {
                Ok(previous) => {
                    macos_put(self, &backup_account, &previous)?;
                    macos_put(self, &marker_account, b"present")?;
                    Ok(true)
                }
                Err(codexhero_macos_keychain::MacKeychainError::NotFound) => {
                    macos_delete(&backup_account)?;
                    macos_put(self, &marker_account, b"absent")?;
                    Ok(false)
                }
                Err(error) => Err(map_macos(error)),
            };
        }

        #[cfg(target_os = "windows")]
        {
            let active = self.entry()?;
            let rollback = self.rollback_entry(operation_id)?;
            let marker = self.rollback_marker_entry(operation_id)?;
            match marker.get_password() {
                Ok(mut value) => {
                    let result = match value.as_str() {
                        "present" => Ok(true),
                        "absent" => Ok(false),
                        _ => Err(unavailable()),
                    };
                    use zeroize::Zeroize;
                    value.zeroize();
                    return result;
                }
                Err(keyring::Error::NoEntry) => {}
                Err(error) => return Err(map_keyring(error)),
            }
            return match active.get_password() {
                Ok(mut previous) => {
                    let result = rollback.set_password(&previous).map_err(map_keyring);
                    use zeroize::Zeroize;
                    previous.zeroize();
                    result?;
                    marker.set_password("present").map_err(map_keyring)?;
                    Ok(true)
                }
                Err(keyring::Error::NoEntry) => {
                    delete_if_present(&rollback)?;
                    marker.set_password("absent").map_err(map_keyring)?;
                    Ok(false)
                }
                Err(error) => Err(map_keyring(error)),
            };
        }

        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        Err(unavailable())
    }

    async fn rollback_replacement(&self, operation_id: uuid::Uuid) -> Result<(), RedactedError> {
        #[cfg(target_os = "macos")]
        {
            let marker_account = rollback_marker_account(operation_id);
            let backup_account = rollback_account(operation_id);
            let marker = match macos_get(&marker_account) {
                Ok(marker) => marker,
                Err(codexhero_macos_keychain::MacKeychainError::NotFound) => {
                    return Err(unavailable());
                }
                Err(error) => return Err(map_macos(error)),
            };
            if marker.as_slice() == b"restored" {
                macos_delete(&backup_account)?;
                return macos_delete(&marker_account);
            }
            let existed_before = marker.as_slice() == b"present";
            if !existed_before && marker.as_slice() != b"absent" {
                return Err(unavailable());
            }
            if existed_before {
                let previous = macos_get(&backup_account).map_err(map_macos)?;
                macos_put(self, CREDENTIAL_ACCOUNT, &previous)?;
            } else {
                macos_delete(CREDENTIAL_ACCOUNT)?;
            }
            macos_put(self, &marker_account, b"restored")?;
            macos_delete(&backup_account)?;
            return macos_delete(&marker_account);
        }

        #[cfg(target_os = "windows")]
        {
            let active = self.entry()?;
            let rollback = self.rollback_entry(operation_id)?;
            let marker = self.rollback_marker_entry(operation_id)?;
            let mut marker_value = match marker.get_password() {
                Ok(value) => value,
                Err(keyring::Error::NoEntry) => {
                    return Err(unavailable());
                }
                Err(error) => return Err(map_keyring(error)),
            };
            if marker_value == "restored" {
                use zeroize::Zeroize;
                marker_value.zeroize();
                delete_if_present(&rollback)?;
                return delete_if_present(&marker);
            }
            let existed_before = marker_value == "present";
            if !existed_before && marker_value != "absent" {
                use zeroize::Zeroize;
                marker_value.zeroize();
                return Err(unavailable());
            }
            use zeroize::Zeroize;
            marker_value.zeroize();
            if existed_before {
                let mut previous = rollback.get_password().map_err(map_keyring)?;
                let result = active.set_password(&previous).map_err(map_keyring);
                use zeroize::Zeroize;
                previous.zeroize();
                result?;
            } else {
                delete_if_present(&active)?;
            }
            marker.set_password("restored").map_err(map_keyring)?;
            delete_if_present(&rollback)?;
            return delete_if_present(&marker);
        }

        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        Ok(())
    }

    async fn commit_replacement(&self, operation_id: uuid::Uuid) -> Result<(), RedactedError> {
        #[cfg(target_os = "macos")]
        {
            let backup_account = rollback_account(operation_id);
            let marker_account = rollback_marker_account(operation_id);
            match macos_get(&marker_account) {
                Ok(marker) if marker.as_slice() == b"committed" => return Ok(()),
                Ok(marker) if marker.as_slice() == b"present" || marker.as_slice() == b"absent" => {
                    macos_put(self, &marker_account, b"committed")?
                }
                Ok(_) => return Err(unavailable()),
                Err(codexhero_macos_keychain::MacKeychainError::NotFound) => {
                    return Err(unavailable());
                }
                Err(error) => return Err(map_macos(error)),
            }
            macos_delete(&backup_account)?;
            return Ok(());
        }

        #[cfg(target_os = "windows")]
        {
            let rollback = self.rollback_entry(operation_id)?;
            let marker = self.rollback_marker_entry(operation_id)?;
            match marker.get_password() {
                Ok(mut value) => {
                    if value == "committed" {
                        use zeroize::Zeroize;
                        value.zeroize();
                        return Ok(());
                    }
                    if value != "present" && value != "absent" {
                        use zeroize::Zeroize;
                        value.zeroize();
                        return Err(unavailable());
                    }
                    marker.set_password("committed").map_err(map_keyring)?;
                    use zeroize::Zeroize;
                    value.zeroize();
                }
                Err(keyring::Error::NoEntry) => return Err(unavailable()),
                Err(error) => return Err(map_keyring(error)),
            }
            delete_if_present(&rollback)?;
            return Ok(());
        }

        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        Ok(())
    }

    async fn finalize_replacement(&self, operation_id: uuid::Uuid) -> Result<(), RedactedError> {
        #[cfg(target_os = "macos")]
        return match macos_get(&rollback_marker_account(operation_id)) {
            Ok(marker) if marker.as_slice() == b"committed" || marker.as_slice() == b"restored" => {
                macos_delete(&rollback_marker_account(operation_id))
            }
            Err(codexhero_macos_keychain::MacKeychainError::NotFound) => Ok(()),
            _ => Err(unavailable()),
        };

        #[cfg(target_os = "windows")]
        {
            let marker = self.rollback_marker_entry(operation_id)?;
            return match marker.get_password() {
                Ok(mut value) if value == "committed" || value == "restored" => {
                    use zeroize::Zeroize;
                    value.zeroize();
                    delete_if_present(&marker)
                }
                Err(keyring::Error::NoEntry) => Ok(()),
                _ => Err(unavailable()),
            };
        }

        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        Ok(())
    }

    async fn replacement_status(
        &self,
        operation_id: uuid::Uuid,
    ) -> Result<CredentialReplacementStatus, RedactedError> {
        #[cfg(target_os = "macos")]
        return match macos_get(&rollback_marker_account(operation_id)) {
            Ok(marker) if marker.as_slice() == b"committed" => {
                Ok(CredentialReplacementStatus::Committed)
            }
            Ok(marker) if marker.as_slice() == b"present" || marker.as_slice() == b"absent" => {
                Ok(CredentialReplacementStatus::Prepared)
            }
            Err(codexhero_macos_keychain::MacKeychainError::NotFound) => {
                Ok(CredentialReplacementStatus::Missing)
            }
            _ => Ok(CredentialReplacementStatus::Unknown),
        };

        #[cfg(target_os = "windows")]
        {
            let marker = self.rollback_marker_entry(operation_id)?;
            return match marker.get_password() {
                Ok(mut value) => {
                    let status = match value.as_str() {
                        "committed" => CredentialReplacementStatus::Committed,
                        "present" | "absent" => CredentialReplacementStatus::Prepared,
                        _ => CredentialReplacementStatus::Unknown,
                    };
                    use zeroize::Zeroize;
                    value.zeroize();
                    Ok(status)
                }
                Err(keyring::Error::NoEntry) => Ok(CredentialReplacementStatus::Missing),
                Err(error) => Err(map_keyring(error)),
            };
        }

        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        Ok(CredentialReplacementStatus::Unknown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_service_and_account_cannot_be_redirected() {
        assert_eq!(CREDENTIAL_SERVICE, "com.codexhero.desktop.deepseek");
        assert_eq!(CREDENTIAL_ACCOUNT, "api-key");
    }

    #[test]
    fn trusted_helper_path_is_explicit_for_writes() {
        let store = SystemCredentialStore::with_trusted_helper("/Applications/codexhero-helper");
        assert_eq!(
            store.trusted_helper().unwrap(),
            Path::new("/Applications/codexhero-helper")
        );
    }
}
