use uuid::Uuid;

use super::{Keychain, KeychainError};

const SERVICE: &str = "ticketd.source-secrets.v1";

pub(super) struct Platform;

impl Keychain for Platform {
    fn put(&self, reference: Uuid, value: &[u8]) -> Result<(), KeychainError> {
        platform::set(reference, value)
    }

    fn read(&self, reference: Uuid) -> Result<Vec<u8>, KeychainError> {
        platform::get(reference)
    }

    fn delete(&self, reference: Uuid) -> Result<(), KeychainError> {
        platform::delete(reference)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::{KeychainError, SERVICE, Uuid};

    fn use_entry<T>(
        reference: Uuid,
        operation: impl FnOnce(&keyring::Entry) -> Result<T, keyring::Error>,
    ) -> Result<T, KeychainError> {
        // The legacy macOS Keychain interaction setting is process-wide.
        static NONINTERACTIVE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _serial = NONINTERACTIVE
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let _no_prompt = {
            use security_framework::os::macos::keychain::SecKeychain;
            SecKeychain::user_interaction_allowed()
                .map_err(|_| KeychainError::Locked)?
                .then(SecKeychain::disable_user_interaction)
                .transpose()
                .map_err(|_| KeychainError::Locked)?
        };
        let entry = keyring::Entry::new(SERVICE, &reference.to_string()).map_err(map_error)?;
        operation(&entry).map_err(map_error)
    }

    fn map_error(error: keyring::Error) -> KeychainError {
        match error {
            keyring::Error::NoEntry => KeychainError::Missing,
            keyring::Error::NoStorageAccess(_) => KeychainError::Locked,
            keyring::Error::PlatformFailure(error)
                if error
                    .downcast_ref::<security_framework::base::Error>()
                    .is_some_and(|error| matches!(error.code(), -25291 | -25293 | -25308)) =>
            {
                KeychainError::Locked
            }
            _ => KeychainError::Failed,
        }
    }

    pub(super) fn set(reference: Uuid, value: &[u8]) -> Result<(), KeychainError> {
        use_entry(reference, |entry| entry.set_secret(value))
    }

    pub(super) fn get(reference: Uuid) -> Result<Vec<u8>, KeychainError> {
        use_entry(reference, keyring::Entry::get_secret)
    }

    pub(super) fn delete(reference: Uuid) -> Result<(), KeychainError> {
        match use_entry(reference, keyring::Entry::delete_credential) {
            Err(KeychainError::Missing) => Ok(()),
            result => result,
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::{KeychainError, SERVICE, Uuid};
    use crate::keys::windows::{self, Entries};

    struct CredentialManager;

    impl Entries for CredentialManager {
        fn read(&self, name: &str) -> Result<Vec<u8>, KeychainError> {
            use_entry(name, keyring::Entry::get_secret)
        }

        fn write(&self, name: &str, value: &[u8]) -> Result<(), KeychainError> {
            use_entry(name, |entry| entry.set_secret(value))
        }

        fn delete(&self, name: &str) -> Result<(), KeychainError> {
            use_entry(name, keyring::Entry::delete_credential)
        }
    }

    fn use_entry<T>(
        name: &str,
        operation: impl FnOnce(&keyring::Entry) -> Result<T, keyring::Error>,
    ) -> Result<T, KeychainError> {
        let entry = keyring::Entry::new(SERVICE, name).map_err(map_error)?;
        operation(&entry).map_err(map_error)
    }

    fn map_error(error: keyring::Error) -> KeychainError {
        match error {
            keyring::Error::NoEntry => KeychainError::Missing,
            keyring::Error::NoStorageAccess(_) => KeychainError::Locked,
            // Credential Manager can report ERROR_ACCESS_DENIED directly.
            keyring::Error::PlatformFailure(error)
                if error
                    .downcast_ref::<keyring::windows::Error>()
                    .is_some_and(|error| error.0 == 5) =>
            {
                KeychainError::Locked
            }
            _ => KeychainError::Failed,
        }
    }

    pub(super) fn set(reference: Uuid, value: &[u8]) -> Result<(), KeychainError> {
        windows::set(&CredentialManager, reference, value)
    }

    pub(super) fn get(reference: Uuid) -> Result<Vec<u8>, KeychainError> {
        windows::get(&CredentialManager, reference)
    }

    pub(super) fn delete(reference: Uuid) -> Result<(), KeychainError> {
        windows::delete(&CredentialManager, reference)
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use dbus_secret_service::{EncryptionType, Error, Item, SecretService};

    use super::{KeychainError, SERVICE, Uuid};
    use std::collections::HashMap;

    fn connect() -> Result<SecretService, KeychainError> {
        // The keyring backend's default prompt wait is unbounded. Use its pinned
        // underlying Secret Service driver directly to prohibit unlock prompts.
        SecretService::connect_with_max_prompt_timeout(EncryptionType::Dh, 0).map_err(map_error)
    }

    fn map_error(error: Error) -> KeychainError {
        match error {
            Error::Locked | Error::Prompt => KeychainError::Locked,
            Error::Unavailable => KeychainError::Unavailable,
            Error::Dbus(error)
                if matches!(
                    error.name(),
                    Some(
                        "org.freedesktop.DBus.Error.ServiceUnknown"
                            | "org.freedesktop.DBus.Error.NameHasNoOwner"
                            | "org.freedesktop.DBus.Error.NoServer"
                            | "org.freedesktop.DBus.Error.Disconnected"
                            | "org.freedesktop.DBus.Error.Spawn.ExecFailed"
                            | "org.freedesktop.DBus.Error.FileNotFound"
                            | "org.freedesktop.DBus.Error.NotSupported"
                    )
                ) =>
            {
                KeychainError::Unavailable
            }
            Error::Dbus(error)
                if matches!(
                    error.name(),
                    Some(
                        "org.freedesktop.DBus.Error.AccessDenied"
                            | "org.freedesktop.Secret.Error.IsLocked"
                    )
                ) =>
            {
                KeychainError::Locked
            }
            _ => KeychainError::Failed,
        }
    }

    fn attributes(reference: &str) -> HashMap<&str, &str> {
        HashMap::from([("service", SERVICE), ("username", reference)])
    }

    fn find<'a>(service: &'a SecretService, reference: &str) -> Result<Item<'a>, KeychainError> {
        let mut items = service
            .search_items(attributes(reference))
            .map_err(map_error)?;
        match (items.unlocked.len(), items.locked.len()) {
            (1, 0) => items.unlocked.pop().ok_or(KeychainError::Missing),
            (0, 0) => Err(KeychainError::Missing),
            (0, 1) => Err(KeychainError::Locked),
            _ => Err(KeychainError::Failed),
        }
    }

    pub(super) fn set(reference: Uuid, value: &[u8]) -> Result<(), KeychainError> {
        let service = connect()?;
        let collection = service
            .get_default_collection()
            .map_err(|error| match error {
                Error::NoResult => KeychainError::Unavailable,
                error => map_error(error),
            })?;
        if collection.is_locked().map_err(map_error)? {
            return Err(KeychainError::Locked);
        }
        collection
            .create_item(
                "ticketd source credential",
                attributes(&reference.to_string()),
                value,
                true,
                "text/plain",
            )
            .map_err(|error| match map_error(error) {
                // Once sending the write has been attempted, keep the staged
                // UUID until we can verify there is no partial entry.
                KeychainError::Unavailable => KeychainError::Failed,
                other => other,
            })?;
        Ok(())
    }

    pub(super) fn get(reference: Uuid) -> Result<Vec<u8>, KeychainError> {
        find(&connect()?, &reference.to_string())?
            .get_secret()
            .map_err(map_error)
    }

    pub(super) fn delete(reference: Uuid) -> Result<(), KeychainError> {
        match find(&connect()?, &reference.to_string()) {
            Ok(item) => item.delete().map_err(map_error),
            Err(KeychainError::Missing) => Ok(()),
            Err(error) => Err(error),
        }
    }
}
