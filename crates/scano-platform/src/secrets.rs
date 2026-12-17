use scano_core::config::SecretStore;
use std::io;

#[derive(Default)]
pub struct SystemSecretStore;

impl SecretStore for SystemSecretStore {
    fn get(&self, key: &str) -> io::Result<Option<String>> {
        let entry = keyring::Entry::new("scano", key).map_err(io::Error::other)?;
        match entry.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(io::Error::other(error)),
        }
    }

    fn set(&mut self, key: &str, value: &str) -> io::Result<()> {
        keyring::Entry::new("scano", key)
            .and_then(|entry| entry.set_password(value))
            .map_err(io::Error::other)
    }
}
