//! What the lists a person names and orders share: a Project's statuses, its fields and a
//! choice field's options.

use crate::Error;

/// The longest name one of them may have.
pub(crate) const MAX_NAME: usize = 80;
/// The space left between two positions, so that moving one changes one row.
pub(crate) const GAP: i64 = 1000;

/// The trimmed name, or why it cannot be one: `noun` says of what, and `also` is a
/// character it may not have besides line breaks.
pub(crate) fn trimmed<'a>(
    noun: &str,
    name: &'a str,
    also: Option<char>,
) -> Result<&'a str, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(format!("a {noun} name cannot be empty"));
    }
    if name.contains(['\n', '\r']) || also.is_some_and(|c| name.contains(c)) {
        let without = also.map(|c| format!(" without '{c}'")).unwrap_or_default();
        return Err(format!("a {noun} name is one line{without}"));
    }
    if name.chars().count() > MAX_NAME {
        return Err(format!("a {noun} name has at most {MAX_NAME} characters"));
    }
    Ok(name)
}

/// The position of a row that goes to `index` among `others`, their ids and positions in
/// order. Only when no gap is left there are they numbered again, through `renumber`.
pub(crate) fn position_at(
    others: &[(&str, i64)],
    index: usize,
    mut renumber: impl FnMut(&str, i64) -> Result<(), Error>,
) -> Result<i64, Error> {
    let below = index.checked_sub(1).and_then(|i| others.get(i));
    Ok(match (below, others.get(index)) {
        (Some(&(_, below)), Some(&(_, above))) if above - below > 1 => below + (above - below) / 2,
        (Some(_), Some(_)) => {
            for (number, &(id, _)) in (1..).zip(others) {
                renumber(id, number * GAP)?;
            }
            // Between the new positions of the two neighbours.
            i64::try_from(index).unwrap_or_default() * GAP + GAP / 2
        }
        (Some(&(_, below)), None) => below + GAP,
        (None, Some(&(_, above))) => above - GAP,
        (None, None) => GAP,
    })
}
