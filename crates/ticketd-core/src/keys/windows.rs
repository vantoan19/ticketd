use super::{KeychainError, SERVICE, Uuid};
use ticketd_source_sdk::VALUE_LIMIT;

const PART_SIZE: usize = 2560;
const MAX_PARTS: usize = VALUE_LIMIT.div_ceil(PART_SIZE);
// A legacy credential is UTF-8. This prefix cannot match one.
const INDEX: &[u8] = b"\xffticketd.key.parts.v1:";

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
        _ => KeychainError::Failed,
    }
}

fn index(value: &[u8]) -> Result<Option<(u8, usize)>, KeychainError> {
    let Some(parts) = value.strip_prefix(INDEX) else {
        return Ok(None);
    };
    match parts {
        [set @ (b'a' | b'b'), count] if (1..=MAX_PARTS).contains(&usize::from(*count)) => {
            Ok(Some((*set, usize::from(*count))))
        }
        _ => Err(KeychainError::Failed),
    }
}

fn part_name(reference: Uuid, set: u8, number: usize) -> String {
    format!("{reference}.{}.{number}", char::from(set))
}

pub(super) fn set(reference: Uuid, value: &[u8]) -> Result<(), KeychainError> {
    let name = reference.to_string();
    let previous = use_entry(&name, keyring::Entry::get_secret);
    let set = match previous {
        Ok(previous) if index(&previous)?.is_some_and(|(set, _)| set == b'a') => b'b',
        Ok(_) | Err(KeychainError::Missing) => b'a',
        Err(error) => return Err(error),
    };
    let mut chunks = value.chunks(PART_SIZE);
    let size = chunks.len();
    if size <= 1 {
        return use_entry(&name, |entry| entry.set_secret(value));
    }
    if size > MAX_PARTS {
        return Err(KeychainError::Failed);
    }
    for (number, chunk) in chunks.by_ref().enumerate() {
        use_entry(&part_name(reference, set, number), |entry| {
            entry.set_secret(chunk)
        })?;
    }
    // Readers either see the previous entry or a complete new set of parts.
    let header = [INDEX, &[set, size as u8]].concat();
    use_entry(&name, |entry| entry.set_secret(&header))
}

pub(super) fn get(reference: Uuid) -> Result<Vec<u8>, KeychainError> {
    let value = use_entry(&reference.to_string(), keyring::Entry::get_secret)?;
    let Some((set, size)) = index(&value)? else {
        return Ok(value);
    };
    let mut value = Vec::new();
    for number in 0..size {
        let part = use_entry(
            &part_name(reference, set, number),
            keyring::Entry::get_secret,
        )?;
        if part.len() > PART_SIZE || value.len() + part.len() > VALUE_LIMIT {
            return Err(KeychainError::Failed);
        }
        value.extend(part);
    }
    Ok(value)
}

pub(super) fn delete(reference: Uuid) -> Result<(), KeychainError> {
    fn delete_item(name: &str) -> Result<(), KeychainError> {
        match use_entry(name, keyring::Entry::delete_credential) {
            Err(KeychainError::Missing) => Ok(()),
            result => result,
        }
    }
    // The writer may have died before publishing an index for its parts.
    for set in [b'a', b'b'] {
        for number in 0..MAX_PARTS {
            delete_item(&part_name(reference, set, number))?;
        }
    }
    delete_item(&reference.to_string())
}
