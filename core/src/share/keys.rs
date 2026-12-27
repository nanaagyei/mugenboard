//! Where the keys of shared projects are kept: in Mugen's data file, locked with one storage key
//! that is in the system's password store. A copy of the data file alone opens nothing.

use super::crypto::{self, DeviceKeys, Key};
use crate::connector::secrets::Secrets;
use crate::error::CoreError;

const STORED: &str = "mugen share stored keys v1";
/// Not a name a connector can have, so none can ask for it.
const OWNER: &str = "mugen sharing";
const ACCOUNT: &str = "storage key";

/// The key that locks this computer's sharing keys. Reading it can bring up the system's prompt.
pub struct StorageKey(Key);

impl StorageKey {
    pub fn load(secrets: &Secrets) -> Result<Self, CoreError> {
        let kept = secrets.keep(OWNER, ACCOUNT, || Ok(crypto::text(Key::new()?.bytes())))?;
        Ok(Self(Key::from_bytes(&crypto::bytes(&kept)?)?))
    }

    pub(super) fn lock(&self, number: &str, keys: &DeviceKeys) -> Result<String, CoreError> {
        Ok(crypto::text(&self.0.encrypt(STORED, &[number.as_bytes()], keys.bytes())?))
    }

    pub(super) fn open(&self, number: &str, locked: &str) -> Result<DeviceKeys, CoreError> {
        let opened = self.0.decrypt(STORED, &[number.as_bytes()], &crypto::bytes(locked)?).map_err(|_| {
            CoreError::invalid(
                "This computer's keys for the shared project can't be opened. Leave it here and ask to join again.",
            )
        })?;
        DeviceKeys::from_bytes(&opened)
    }
}

#[cfg(test)]
impl StorageKey {
    pub(super) fn test() -> Self {
        Self(Key::from_bytes(&[3; 32]).unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_storage_key_is_made_once_and_locks_for_one_project() {
        let folder = std::env::temp_dir().join(format!("mugen-share-keys-{}", crate::db::new_id()));
        let secrets = Secrets::File(folder.join("secrets.json"));
        let (first, again) = (StorageKey::load(&secrets).unwrap(), StorageKey::load(&secrets).unwrap());
        let keys = DeviceKeys::new().unwrap();
        let locked = first.lock("one", &keys).unwrap();
        assert_eq!(again.open("one", &locked).unwrap().device(), keys.device());
        assert!(again.open("two", &locked).is_err());
        assert!(StorageKey::test().open("one", &locked).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
