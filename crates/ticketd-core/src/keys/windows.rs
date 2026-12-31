use super::KeychainError;
use ticketd_source_sdk::VALUE_LIMIT;
use uuid::Uuid;

const PART_SIZE: usize = 2560;
const MAX_PARTS: usize = VALUE_LIMIT.div_ceil(PART_SIZE);
// A legacy credential is UTF-8. This prefix cannot match one.
const INDEX: &[u8] = b"\xffticketd.key.parts.v1:";

pub(super) trait Entries {
    fn read(&self, name: &str) -> Result<Vec<u8>, KeychainError>;
    fn write(&self, name: &str, value: &[u8]) -> Result<(), KeychainError>;
    fn delete(&self, name: &str) -> Result<(), KeychainError>;
}

fn index(value: &[u8]) -> Result<Option<(u8, usize)>, KeychainError> {
    let Some(parts) = value.strip_prefix(INDEX) else {
        return Ok(None);
    };
    match parts {
        [set @ (b'a' | b'b'), count] if (2..=MAX_PARTS).contains(&usize::from(*count)) => {
            Ok(Some((*set, usize::from(*count))))
        }
        _ => Err(KeychainError::Failed),
    }
}

fn part_name(reference: Uuid, set: u8, number: usize) -> String {
    format!("{reference}.{}.{number}", char::from(set))
}

pub(super) fn set(
    entries: &impl Entries,
    reference: Uuid,
    value: &[u8],
) -> Result<(), KeychainError> {
    if value.len() > VALUE_LIMIT {
        return Err(KeychainError::Failed);
    }
    let name = reference.to_string();
    let previous = entries.read(&name);
    let set = match previous {
        Ok(previous) if index(&previous)?.is_some_and(|(set, _)| set == b'a') => b'b',
        Ok(_) | Err(KeychainError::Missing) => b'a',
        Err(error) => return Err(error),
    };
    let mut chunks = value.chunks(PART_SIZE);
    let size = chunks.len();
    if size <= 1 {
        return entries.write(&name, value);
    }
    for (number, chunk) in chunks.by_ref().enumerate() {
        entries.write(&part_name(reference, set, number), chunk)?;
    }
    // Readers either see the previous entry or a complete new set of parts.
    let header = [INDEX, &[set, size as u8]].concat();
    entries.write(&name, &header)
}

pub(super) fn get(entries: &impl Entries, reference: Uuid) -> Result<Vec<u8>, KeychainError> {
    let value = entries.read(&reference.to_string())?;
    let Some((set, size)) = index(&value)? else {
        return if value.len() <= PART_SIZE {
            Ok(value)
        } else {
            Err(KeychainError::Failed)
        };
    };
    let mut value = Vec::new();
    for number in 0..size {
        let part = entries.read(&part_name(reference, set, number))?;
        if part.is_empty()
            || part.len() > PART_SIZE
            || (number + 1 < size && part.len() != PART_SIZE)
            || value.len() + part.len() > VALUE_LIMIT
        {
            return Err(KeychainError::Failed);
        }
        value.extend(part);
    }
    Ok(value)
}

pub(super) fn delete(entries: &impl Entries, reference: Uuid) -> Result<(), KeychainError> {
    let delete_item = |name: &str| match entries.delete(name) {
        Err(KeychainError::Missing) => Ok(()),
        result => result,
    };
    // The writer may have died before publishing an index for its parts.
    for set in *b"ab" {
        for number in 0..MAX_PARTS {
            delete_item(&part_name(reference, set, number))?;
        }
    }
    delete_item(&reference.to_string())
}

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        collections::HashMap,
    };

    use super::*;

    #[derive(Default)]
    struct Memory {
        slots: RefCell<HashMap<String, Vec<u8>>>,
        refuse_index: Cell<bool>,
    }

    impl Entries for Memory {
        fn read(&self, name: &str) -> Result<Vec<u8>, KeychainError> {
            self.slots
                .borrow()
                .get(name)
                .cloned()
                .ok_or(KeychainError::Missing)
        }

        fn write(&self, name: &str, value: &[u8]) -> Result<(), KeychainError> {
            assert!(
                value.len() <= 2560,
                "Credential Manager rejected the oversized blob"
            );
            if self.refuse_index.get() && !name.contains('.') {
                return Err(KeychainError::Locked);
            }
            self.slots.borrow_mut().insert(name.into(), value.into());
            Ok(())
        }

        fn delete(&self, name: &str) -> Result<(), KeychainError> {
            self.slots
                .borrow_mut()
                .remove(name)
                .map(|_| ())
                .ok_or(KeychainError::Missing)
        }
    }

    #[test]
    fn reads_legacy_and_round_trips_credential_manager_limits() {
        let entries = Memory::default();
        let reference = Uuid::new_v4();
        entries.write(&reference.to_string(), b"legacy").unwrap();
        assert_eq!(get(&entries, reference).unwrap(), b"legacy");
        for len in [2560, 2561, 65536] {
            let key = vec![b'x'; len];
            set(&entries, reference, &key).unwrap();
            assert_eq!(get(&entries, reference).unwrap(), key);
        }
        assert!(matches!(
            set(&entries, reference, &vec![b'x'; 65537]),
            Err(KeychainError::Failed)
        ));
        assert_eq!(get(&entries, reference).unwrap().len(), 65536);
    }

    #[test]
    fn rejects_short_parts_and_an_index_for_a_single_part() {
        let entries = Memory::default();
        let reference = Uuid::new_v4();
        let name = reference.to_string();
        let key = vec![b'x'; 2561];
        set(&entries, reference, &key).unwrap();
        entries
            .write(&part_name(reference, b'a', 0), b"short")
            .unwrap();
        assert!(matches!(
            get(&entries, reference),
            Err(KeychainError::Failed)
        ));
        entries
            .write(&part_name(reference, b'a', 0), &key[..2560])
            .unwrap();
        entries.write(&part_name(reference, b'a', 1), b"").unwrap();
        assert!(matches!(
            get(&entries, reference),
            Err(KeychainError::Failed)
        ));
        entries.write(&name, &[INDEX, &[b'a', 1]].concat()).unwrap();
        assert!(matches!(
            get(&entries, reference),
            Err(KeychainError::Failed)
        ));
        entries
            .write(&name, &[INDEX, &[b'a', 27]].concat())
            .unwrap();
        assert!(matches!(
            get(&entries, reference),
            Err(KeychainError::Failed)
        ));
    }

    #[test]
    fn interrupted_index_write_preserves_previous_value_and_delete_cleans_both_sets() {
        let entries = Memory::default();
        let reference = Uuid::new_v4();
        let old = vec![b'a'; 65536];
        set(&entries, reference, &old).unwrap();
        entries.refuse_index.set(true);
        let new = vec![b'b'; 2561];
        assert!(matches!(
            set(&entries, reference, &new),
            Err(KeychainError::Locked)
        ));
        assert_eq!(get(&entries, reference).unwrap(), old);
        entries.refuse_index.set(false);
        set(&entries, reference, &new).unwrap();
        assert_eq!(get(&entries, reference).unwrap(), new);
        delete(&entries, reference).unwrap();
        assert!(entries.slots.borrow().is_empty());

        entries.refuse_index.set(true);
        assert!(set(&entries, reference, &new).is_err());
        assert!(matches!(
            get(&entries, reference),
            Err(KeychainError::Missing)
        ));
        delete(&entries, reference).unwrap();
        assert!(entries.slots.borrow().is_empty());
    }
}
