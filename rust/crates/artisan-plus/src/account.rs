//! Local account numbers, ported from `plus/account.py`.
//!
//! Each server account ID is given a small local number the first time it is seen.
//! The number is used to name per-account cache files (see [`crate::sync`]).
//! Numbers are assigned in order (0, 1, 2, ...) and never change.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::config;
use crate::error::PlusError;
use crate::storage::{read_json, write_json};

/// Register mapping server account IDs to local account numbers, stored as JSON.
#[derive(Debug)]
pub struct AccountRegister {
    path: PathBuf,
    entries: BTreeMap<String, i64>,
}

impl AccountRegister {
    /// Opens the register in `dir`, creating an empty one if the file is missing.
    ///
    /// # Errors
    ///
    /// [`PlusError::Storage`] if the file exists but cannot be read or parsed.
    pub fn open(dir: &Path) -> Result<Self, PlusError> {
        let path = dir.join(format!("{}.json", config::ACCOUNT_CACHE));
        let entries = read_json::<BTreeMap<String, i64>>(&path)?.unwrap_or_default();
        Ok(Self { path, entries })
    }

    /// Returns the local number for `account_id`, assigning the next free number if
    /// it has none yet.
    ///
    /// # Errors
    ///
    /// [`PlusError::Storage`] if the register cannot be saved.
    pub fn set_account(&mut self, account_id: &str) -> Result<i64, PlusError> {
        if let Some(nr) = self.entries.get(account_id) {
            return Ok(*nr);
        }
        let new_nr = i64::try_from(self.entries.len()).unwrap_or(i64::MAX);
        self.entries.insert(account_id.to_owned(), new_nr);
        if let Err(e) = write_json(&self.path, &self.entries) {
            self.entries.remove(account_id);
            return Err(e);
        }
        Ok(new_nr)
    }

    /// The local number of `account_id`, if it has one.
    #[must_use]
    pub fn account_nr(&self, account_id: &str) -> Option<i64> {
        self.entries.get(account_id).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("artisan-plus-account-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn first_account_gets_zero_then_increments() {
        let dir = temp_dir("incr");
        let mut reg = AccountRegister::open(&dir).unwrap();
        assert_eq!(reg.set_account("acc-a").unwrap(), 0);
        assert_eq!(reg.set_account("acc-b").unwrap(), 1);
        assert_eq!(reg.set_account("acc-c").unwrap(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn existing_account_keeps_its_number() {
        let dir = temp_dir("consistency");
        let mut reg = AccountRegister::open(&dir).unwrap();
        let first = reg.set_account("acc-a").unwrap();
        reg.set_account("acc-b").unwrap();
        assert_eq!(reg.set_account("acc-a").unwrap(), first);
        assert_eq!(reg.account_nr("acc-b"), Some(1));
        assert_eq!(reg.account_nr("nope"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn numbers_survive_reopening() {
        let dir = temp_dir("reopen");
        {
            let mut reg = AccountRegister::open(&dir).unwrap();
            reg.set_account("acc-a").unwrap();
            reg.set_account("acc-b").unwrap();
        }
        let mut reg = AccountRegister::open(&dir).unwrap();
        assert_eq!(reg.set_account("acc-b").unwrap(), 1);
        assert_eq!(reg.set_account("acc-c").unwrap(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn corrupt_register_is_an_error_not_a_reset() {
        let dir = temp_dir("corrupt");
        std::fs::write(dir.join("account.json"), b"{not json").unwrap();
        assert!(matches!(AccountRegister::open(&dir), Err(PlusError::Storage(_))));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
