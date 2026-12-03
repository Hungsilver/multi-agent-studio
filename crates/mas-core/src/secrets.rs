//! OS credential store (Windows Credential Manager). Secrets never go into
//! SQLite and are only returned to the UI on an explicit "reveal".

use crate::error::{AppError, Result};

const SERVICE: &str = "MultiAgentStudio2";

#[derive(Clone, Default)]
pub struct Secrets {
    /// Test-only in-memory store; `None` means the real OS store.
    mem: Option<std::sync::Arc<parking_lot::Mutex<std::collections::HashMap<String, String>>>>,
}

impl Secrets {
    pub fn os() -> Self {
        Self { mem: None }
    }
    pub fn in_memory() -> Self {
        Self { mem: Some(Default::default()) }
    }

    pub async fn set(&self, key: &str, value: &str) -> Result<()> {
        if let Some(m) = &self.mem {
            m.lock().insert(key.to_string(), value.to_string());
            return Ok(());
        }
        let (k, v) = (key.to_string(), value.to_string());
        tokio::task::spawn_blocking(move || entry(&k)?.set_password(&v).map_err(err)).await?
    }

    pub async fn get(&self, key: &str) -> Result<Option<String>> {
        if let Some(m) = &self.mem {
            return Ok(m.lock().get(key).cloned());
        }
        let k = key.to_string();
        tokio::task::spawn_blocking(move || match entry(&k)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(err(e)),
        })
        .await?
    }

    pub async fn delete(&self, key: &str) -> Result<()> {
        if let Some(m) = &self.mem {
            m.lock().remove(key);
            return Ok(());
        }
        let k = key.to_string();
        tokio::task::spawn_blocking(move || match entry(&k)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(err(e)),
        })
        .await?
    }
}

fn entry(key: &str) -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, key).map_err(err)
}

fn err(e: keyring::Error) -> AppError {
    AppError::new("SECRETS", format!("Không truy cập được kho mật khẩu của hệ điều hành: {e}"))
}
