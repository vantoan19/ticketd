//! The working copy of a Design: an attempt's files as ordinary files in an Agent's
//! scratchpad. The attempt is the copy that counts; the folder may vanish at any time.
//!
//! `<scratchpad>/design-<id>/` holds the files. Beside it `design-<id>.copy.json` keeps
//! the digests ticketd last saw saved, which tells a file the Agent changed from one that
//! is only behind the saved work. There are no rules here about who may do what.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use super::*;
use crate::discussions::revisions;

const PREFIX: &str = "design-";
const RECORD: &str = ".copy.json";
/// The saved contents of a file that the folder holds differently.
const SAVED: &str = ".saved";
const FILE_LIMIT: usize = 2_000;
/// Why a file stays in the folder of a version that waits for the person.
const WAITS: &str = "stays in your folder only, because the unfinished version waits for the \
                     person's decision and takes nothing more";
/// Files whose text may name another file of the Design.
const NAMING: [&str; 5] = ["html", "htm", "css", "js", "json"];
/// New files of these kinds are part of the Design once a page names them.
const ASSETS: [&str; 16] = [
    "html", "htm", "css", "js", "json", "svg", "png", "jpg", "jpeg", "gif", "webp", "avif", "woff",
    "woff2", "ttf", "otf",
];

/// Whether a scratchpad holds any working copy at all, without opening the Workspace.
pub fn has_design_copy(scratchpad: &Path) -> bool {
    fs::read_dir(scratchpad).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let name = entry.file_name();
            name.to_str()
                .is_some_and(|name| name.starts_with(PREFIX) && name.ends_with(RECORD))
        })
    })
}

/// What a fill or a take-over found and did. Names are files in `folder`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DesignCopy {
    pub attempt_id: String,
    pub folder: PathBuf,
    /// When the unfinished version last got work.
    pub saved_at: String,
    /// The screens that have unfinished work.
    pub screens: Vec<String>,
    /// Put into the folder by this fill.
    pub restored: Vec<String>,
    /// Saved from the folder into the unfinished version by this call.
    pub saved: Vec<String>,
    /// Changed both in the folder and in the saved work. Neither was overwritten.
    pub differing: Vec<String>,
    /// Not saved, and why.
    pub skipped: Vec<DesignCopySkip>,
    /// Files ticketd does not know. They stay in the folder and are not saved.
    pub unknown: Vec<String>,
    /// The same in plain words, for the Agent.
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignCopySkip {
    pub name: String,
    pub reason: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Record {
    attempt: String,
    /// Digests of the files as ticketd last saw them saved.
    files: BTreeMap<String, String>,
    /// Digests of files ticketd does not know, so that they count as seen.
    #[serde(default)]
    ignored: BTreeMap<String, String>,
    /// Differences the Agent was told of and has not settled.
    #[serde(default)]
    disputed: BTreeMap<String, Dispute>,
}

/// Both sides of a difference as they were when it was reported.
#[derive(Serialize, Deserialize)]
struct Dispute {
    folder: String,
    saved: String,
}

/// One regular file of the folder, copied where nothing else writes.
struct Found {
    staged: PathBuf,
    sha256: String,
}

#[derive(Default)]
struct Scan {
    files: BTreeMap<String, Found>,
    folders: Vec<String>,
    skipped: Vec<DesignCopySkip>,
}

fn skip(name: &str, reason: impl Into<String>) -> DesignCopySkip {
    DesignCopySkip {
        name: name.to_owned(),
        reason: reason.into(),
    }
}

fn extension(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|found| found.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// A folder's name for one Design: its Artifact, or the attempt that will make one.
fn key(attempt: &ArtifactAttempt) -> &str {
    attempt.artifact_id.as_deref().unwrap_or(&attempt.id)
}

pub(super) fn copy_folder(scratchpad: &Path, key: &str) -> PathBuf {
    scratchpad.join(format!("{PREFIX}{key}"))
}

fn record_path(scratchpad: &Path, key: &str) -> PathBuf {
    scratchpad.join(format!("{PREFIX}{key}{RECORD}"))
}

/// A record that is missing or unreadable is none: nothing is then taken as the Agent's
/// change unless ticketd never had the file.
fn read_copy_record(scratchpad: &Path, key: &str) -> Option<Record> {
    let path = record_path(scratchpad, key);
    if !fs::symlink_metadata(&path).is_ok_and(|found| found.is_file()) {
        return None;
    }
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// The Designs and New Designs a scratchpad keeps a record of, readable or not.
fn copy_keys(scratchpad: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(scratchpad) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let key = name.to_str()?.strip_prefix(PREFIX)?.strip_suffix(RECORD)?;
            Some(key.to_owned())
        })
        .collect()
}

/// Whether the Agent left anything of its own in a copy.
fn holds_files(folder: &Path) -> bool {
    fs::read_dir(folder).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            !name.starts_with('.') && !name.ends_with(SAVED)
        })
    })
}

/// Put `bytes` at `folder/name`, replacing a link itself and never writing through one.
pub(super) fn put(folder: &Path, name: &str, bytes: &mut impl Read) -> io::Result<()> {
    let mut file = tempfile::Builder::new()
        .prefix(".ticketd-")
        .tempfile_in(folder)?;
    io::copy(bytes, &mut file)?;
    file.flush()?;
    file.persist(folder.join(name))
        .map_err(|error| error.error)?;
    Ok(())
}

fn write_record(scratchpad: &Path, key: &str, record: &Record) -> Result<(), Error> {
    let bytes = serde_json::to_vec(record)?;
    put(
        scratchpad,
        &format!("{PREFIX}{key}{RECORD}"),
        &mut bytes.as_slice(),
    )?;
    Ok(())
}

/// The same file, unchanged, so what was copied from it is what it held.
fn unchanged(before: &fs::Metadata, after: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if (before.dev(), before.ino()) != (after.dev(), after.ino()) {
            return false;
        }
    }
    before.len() == after.len() && before.modified().ok() == after.modified().ok()
}

/// Copy one file of the folder into `staging`, without following a link.
fn stage_copy(path: &Path, staging: &Path, name: &str, limit: u64) -> Result<Found, String> {
    let told = |error: io::Error| format!("could not be read: {}", error.kind());
    let listed = fs::symlink_metadata(path).map_err(told)?;
    if !listed.is_file() {
        return Err("is a link or not an ordinary file, so it was not followed".into());
    }
    if listed.len() > limit {
        return Err(format!("is larger than the upload limit of {limit} bytes"));
    }
    let file = File::open(path).map_err(told)?;
    // What was opened is what was listed: a link put there in between is refused.
    if !unchanged(&listed, &file.metadata().map_err(told)?) {
        return Err("changed while it was read; it is saved next time".into());
    }
    let staged = staging.join(name);
    let mut copy = File::create_new(&staged).map_err(told)?;
    io::copy(&mut (&file).take(limit + 1), &mut copy).map_err(told)?;
    if !unchanged(&listed, &file.metadata().map_err(told)?) {
        return Err("was being written; it is saved next time".into());
    }
    let mut copied = File::open(&staged).map_err(told)?;
    let sha256 = backup_archive::digest(&mut copied).map_err(|error| error.to_string())?;
    Ok(Found { staged, sha256 })
}

/// Whether a page or stylesheet asks for something in `folder`.
fn names_a_file_in(texts: &[String], folder: &str) -> bool {
    ["\"", "'", "(", "=", "./"]
        .iter()
        .map(|before| format!("{before}{folder}/"))
        .any(|named| texts.iter().any(|text| text.contains(&named)))
}

/// The files of one copy. Hidden files and folders are the Agent's own.
fn scan(folder: &Path, staging: &Path, limit: u64) -> Result<Scan, Error> {
    let mut scan = Scan::default();
    let mut entries = fs::read_dir(folder)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    if entries.len() > FILE_LIMIT {
        return Err(invalid(format!(
            "the working copy holds more than {FILE_LIMIT} files; remove what is not part of the Design"
        )));
    }
    for entry in entries {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if name.starts_with('.') || name.ends_with(SAVED) {
            continue;
        }
        if entry.file_type()?.is_dir() {
            scan.folders.push(name);
            continue;
        }
        if !attachments::valid_filename(&name) || name.chars().any(char::is_control) {
            scan.skipped.push(skip(&name, "is not a plain filename"));
            continue;
        }
        match stage_copy(&entry.path(), staging, &name, limit) {
            Ok(found) => {
                scan.files.insert(name, found);
            }
            Err(reason) => scan.skipped.push(skip(&name, reason)),
        }
    }
    Ok(scan)
}

/// The words the Agent reads about one fill or take-over.
fn told(copy: &DesignCopy) -> String {
    let mut lines = Vec::new();
    if !copy.screens.is_empty() {
        lines.push(format!(
            "Unfinished work, last saved {}, covers these screens: {}. Check them before you go on.",
            copy.saved_at,
            copy.screens.join(", ")
        ));
    }
    if !copy.restored.is_empty() {
        lines.push(format!(
            "Put into the folder: {}.",
            copy.restored.join(", ")
        ));
    }
    if !copy.saved.is_empty() {
        lines.push(format!(
            "Saved from the folder into the unfinished version: {}.",
            copy.saved.join(", ")
        ));
    }
    if !copy.differing.is_empty() {
        lines.push(format!(
            "The folder and the saved work differ in {}. Nothing was overwritten: the saved \
             contents are beside each as NAME{SAVED}. Neither is saved until you change NAME, \
             remove NAME{SAVED} to keep yours, or hand its screen over by name.",
            copy.differing.join(", ")
        ));
    }
    if !copy.skipped.is_empty() {
        let skipped: Vec<String> = copy
            .skipped
            .iter()
            .map(|skipped| format!("{} {}", skipped.name, skipped.reason))
            .collect();
        lines.push(format!("Not saved: {}.", skipped.join("; ")));
    }
    if !copy.unknown.is_empty() {
        lines.push(format!(
            "Kept in the folder and not part of the Design: {}.",
            copy.unknown.join(", ")
        ));
    }
    lines.join(" ")
}

fn delivered_screens(design: &ArtifactDesign, delivered: &HashSet<String>) -> Vec<String> {
    design
        .screens
        .iter()
        .filter(|screen| delivered.contains(&screen.id))
        .map(|screen| screen.id.clone())
        .collect()
}

/// Whether this is the Claude Design ZIP that the held files were converted from, and
/// so no longer part of the work.
pub(crate) fn replaced_zip(
    base: &ArtifactVersion,
    member: &ArtifactMember,
    held: &[ArtifactMember],
) -> bool {
    member.name == base.primary
        && crate::attachment_previews::is_zip_name(&member.filename)
        && held
            .iter()
            .any(|held| held.name == design::claude::RUNTIME_NAME)
}

/// The saved contents by name: the starting version under what the attempt holds.
fn saved_members<'a>(
    base: Option<&'a ArtifactVersion>,
    held: &'a [ArtifactMember],
) -> BTreeMap<&'a str, &'a ArtifactMember> {
    base.map_or(&[][..], |version| version.members.as_slice())
        .iter()
        .filter(|member| !base.is_some_and(|base| replaced_zip(base, member, held)))
        .chain(held)
        .map(|member| (member.name.as_str(), member))
        .collect()
}

impl Workspace {
    /// A version's Files in a scratchpad, only to read: no unfinished version, so nothing
    /// saved from there counts. A file the Agent changed stays as it is and is named in
    /// the answered note.
    pub(super) fn view_design_copy(
        &self,
        artifact_id: &str,
        version: &ArtifactVersion,
        scratchpad: &Path,
    ) -> Result<(PathBuf, Option<String>), Error> {
        let folder = copy_folder(scratchpad, artifact_id);
        if fs::symlink_metadata(&folder).is_ok_and(|found| !found.is_dir()) {
            fs::remove_file(&folder).or_else(|_| fs::remove_dir(&folder))?;
        }
        fs::create_dir_all(&folder)?;
        let _files = self.attachment_backup_lock()?;
        let mut kept = read_copy_record(scratchpad, artifact_id).unwrap_or_default();
        kept.attempt = String::new();
        kept.disputed.clear();
        if let Some(converted) = self.converted_canvas(version)? {
            // Only what is not there yet: the folder may hold the Agent's own words.
            let list = (ARTIFACT_DESIGN_MEMBER, &converted.list);
            let files = converted.files.iter();
            for (name, bytes) in files
                .map(|(name, _, bytes)| (name.as_str(), bytes))
                .chain([list])
            {
                if fs::symlink_metadata(folder.join(name)).is_err() {
                    put(&folder, name, &mut bytes.as_slice())?;
                }
                let digest = backup_archive::digest(&mut bytes.as_slice())?;
                if path_digest(&folder.join(name)).as_ref() == Some(&digest) {
                    kept.files.insert(name.to_owned(), digest);
                }
            }
            write_record(scratchpad, artifact_id, &kept)?;
            return Ok((folder, None));
        }
        if let Some(design::VersionList::Page(list)) = self.version_list(version)? {
            // The list a single page gets by itself, kept as one of ticketd's own Files.
            let path = folder.join(ARTIFACT_DESIGN_MEMBER);
            if fs::symlink_metadata(&path).is_err() {
                put(&folder, ARTIFACT_DESIGN_MEMBER, &mut list.as_bytes())?;
            }
            let digest = backup_archive::digest(&mut list.as_bytes())?;
            if path_digest(&path).as_ref() == Some(&digest) {
                kept.files.insert(ARTIFACT_DESIGN_MEMBER.to_owned(), digest);
            }
        }
        let mut left = Vec::new();
        for member in &version.members {
            let path = folder.join(&member.name);
            match fs::symlink_metadata(&path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
                Ok(found) if !found.is_file() => {
                    left.push(member.name.as_str());
                    continue;
                }
                Ok(_) => {
                    let found = path_digest(&path);
                    if found.as_ref() != Some(&member.sha256)
                        && (found.is_none() || found.as_ref() != kept.files.get(&member.name))
                    {
                        left.push(member.name.as_str());
                        continue;
                    }
                }
                Err(_) => {}
            }
            if path_digest(&path).as_ref() != Some(&member.sha256) {
                put(
                    &folder,
                    &member.name,
                    &mut self.open_attempt_member(member)?,
                )?;
            }
            kept.files
                .insert(member.name.clone(), member.sha256.clone());
        }
        write_record(scratchpad, artifact_id, &kept)?;
        let note = (!left.is_empty()).then(|| {
            format!(
                "Changed in your folder and left as they are: {}.",
                left.join(", ")
            )
        });
        Ok((folder, note))
    }

    /// The digests of the Files of current, by name; none where there is no such Artifact.
    fn current_digests(&self, artifact_id: &str) -> BTreeMap<String, String> {
        self.artifact(artifact_id, None)
            .map_or_else(|_| Vec::new(), |artifact| artifact.version.members)
            .into_iter()
            .map(|member| (member.name, member.sha256))
            .collect()
    }

    /// Whether a file that ticketd put into the folder, or took from it, is different
    /// there now, from then and from current.
    pub(super) fn design_folder_changed(&self, scratchpad: &Path, artifact_id: &str) -> bool {
        let folder = copy_folder(scratchpad, artifact_id);
        let current = self.current_digests(artifact_id);
        fs::symlink_metadata(&folder).is_ok_and(|found| found.is_dir())
            && read_copy_record(scratchpad, artifact_id).is_some_and(|kept| {
                kept.files.iter().any(|(name, digest)| {
                    let found = path_digest(&folder.join(name));
                    found.as_ref() != Some(digest) && found.as_ref() != current.get(name)
                })
            })
    }

    /// Drop an unfinished version of a Design that holds nothing its starting version does
    /// not, so that a turn that changed nothing leaves nothing behind. The folder stays.
    fn discard_if_nothing_new(&mut self, key: &str, copy: &DesignCopy) -> Result<(), Error> {
        if !copy.differing.is_empty() || !copy.skipped.is_empty() {
            return Ok(());
        }
        let record = read_record(&self.connection, &copy.attempt_id)?;
        if record.attempt.state == ArtifactAttemptState::Finished
            || record.attempt.reason == Some(ArtifactAttemptReason::SaveFailed)
            || delivered_parts(&self.connection, &copy.attempt_id)?
                .iter()
                .any(|part| part != CONVERTED_PART)
        {
            return Ok(());
        }
        // A new Design with no screen handed over leaves no trace, unless its folder
        // holds a list or pages: the next `open --new` goes on with those. Any other
        // attempt that creates an Artifact is the Agent's to keep.
        if record.attempt.artifact_id.is_none() {
            if holds_files(&copy.folder)
                || !crate::design_messages::is_new_attempt(&self.connection, &copy.attempt_id)?
            {
                return Ok(());
            }
        } else {
            let base = self.attempt_base(&record.attempt)?;
            if record.design != Some(self.base_design(base.as_ref())?) {
                return Ok(());
            }
        }
        self.discard_artifact_attempt(&copy.attempt_id)?;
        if let Some(scratchpad) = copy.folder.parent()
            && let Some(mut kept) = read_copy_record(scratchpad, key)
        {
            kept.attempt = String::new();
            write_record(scratchpad, key, &kept)?;
        }
        Ok(())
    }

    /// Put the saved contents beside a file that differs from them, and remember both, so
    /// that nothing is saved over either until the Agent settles it.
    fn dispute(
        &self,
        folder: &Path,
        member: &ArtifactMember,
        found: &str,
        record: &mut Record,
    ) -> Result<(), Error> {
        put(
            folder,
            &format!("{}{SAVED}", member.name),
            &mut self.open_attempt_member(member)?,
        )?;
        record.disputed.insert(
            member.name.clone(),
            Dispute {
                folder: found.to_owned(),
                saved: member.sha256.clone(),
            },
        );
        Ok(())
    }

    /// What the Agent is told about files it changed for a version that now waits for the
    /// person, before its folder is used for something else.
    pub(super) fn left_with_the_person(
        &mut self,
        key: &str,
        scratchpad: &Path,
    ) -> Result<Option<String>, Error> {
        let Some(kept) = read_copy_record(scratchpad, key) else {
            return Ok(None);
        };
        if !revisions::waits_on(&self.connection, &kept.attempt)? {
            return Ok(None);
        }
        let copy = self.take_over_design_copy(&kept.attempt, scratchpad, &[])?;
        Ok((!copy.skipped.is_empty()).then_some(copy.note))
    }

    /// Fill, or fill again, the working copy of one unfinished Design attempt in an
    /// Agent's scratchpad. What the folder holds that is not saved is saved first, and
    /// no file the Agent changed is overwritten. No version is made.
    pub fn fill_design_copy(
        &mut self,
        attempt_id: &str,
        scratchpad: &Path,
    ) -> Result<DesignCopy, Error> {
        let record = read_record(&self.connection, attempt_id)?;
        require_open(&record.attempt)?;
        if record.design.is_none() {
            return Err(invalid("only a Design has a working copy"));
        }
        let key = key(&record.attempt).to_owned();
        let left = self.left_with_the_person(&key, scratchpad)?;
        // What another attempt on this Design left in the folder stays with that one.
        if let Some(other) = read_copy_record(scratchpad, &key)
            && other.attempt != attempt_id
            && read_record(&self.connection, &other.attempt).is_ok()
        {
            self.take_over_design_copy(&other.attempt, scratchpad, &[])?;
        }
        let mut copy = self.take_over_design_copy(attempt_id, scratchpad, &[])?;
        let folder = copy_folder(scratchpad, &key);
        match fs::symlink_metadata(&folder) {
            Ok(found) if !found.is_dir() => {
                fs::remove_file(&folder).or_else(|_| fs::remove_dir(&folder))?;
            }
            _ => {}
        }
        fs::create_dir_all(&folder)?;

        let _files = self.attachment_backup_lock()?;
        let record = read_record(&self.connection, attempt_id)?;
        let base = self.attempt_base(&record.attempt)?;
        let held = files(&self.connection, attempt_id)?;
        let mut kept = read_copy_record(scratchpad, &key).unwrap_or_default();
        if kept.attempt != attempt_id {
            // Differences with another attempt's work are not this one's.
            kept.disputed.clear();
        }
        kept.attempt = attempt_id.to_owned();
        if let Some(design) = &record.design {
            copy.screens =
                delivered_screens(design, &delivered_parts(&self.connection, attempt_id)?);
        }
        for (name, member) in saved_members(base.as_ref(), &held) {
            let path = folder.join(name);
            let replace = match fs::symlink_metadata(&path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => true,
                Err(error) => return Err(error.into()),
                Ok(found) if !found.is_file() => {
                    if !copy.skipped.iter().any(|skipped| skipped.name == name) {
                        copy.skipped.push(skip(
                            name,
                            "is a link or not an ordinary file, so it was not followed",
                        ));
                    }
                    continue;
                }
                Ok(_) => {
                    let found = path_digest(&path);
                    if found.as_ref() == Some(&member.sha256) {
                        false
                    } else if found.is_some()
                        && found.as_ref() == kept.files.get(name)
                        && !kept.disputed.contains_key(name)
                    {
                        // Behind the saved work and untouched since.
                        true
                    } else {
                        if !kept.disputed.contains_key(name) {
                            let found = found.unwrap_or_default();
                            self.dispute(&folder, member, &found, &mut kept)?;
                        }
                        if !copy.differing.iter().any(|differing| differing == name) {
                            copy.differing.push(name.to_owned());
                        }
                        continue;
                    }
                }
            };
            if replace {
                put(&folder, name, &mut self.open_attempt_member(member)?)?;
                copy.restored.push(name.to_owned());
            }
            kept.disputed.remove(name);
            kept.files.insert(name.to_owned(), member.sha256.clone());
        }
        write_record(scratchpad, &key, &kept)?;
        copy.folder = folder;
        copy.note = told(&copy);
        if let Some(left) = left {
            copy.note = format!("{left} {}", copy.note).trim_end().to_owned();
        }
        Ok(copy)
    }

    /// The unfinished version that reading a Design goes by: one that starts from current,
    /// or else the one this Chat's folder is filled from. Never another older one, whose
    /// work a later save has passed.
    pub(super) fn read_attempt(
        &self,
        artifact_id: &str,
        chat_id: &str,
        scratchpad: &Path,
    ) -> Result<Option<ArtifactAttempt>, Error> {
        let current = self.artifact(artifact_id, None)?.current_version_id;
        if let Some(attempt) = self.working_attempt(artifact_id, chat_id, Some(&current))? {
            return Ok(Some(attempt));
        }
        let Some(kept) = read_copy_record(scratchpad, artifact_id) else {
            return Ok(None);
        };
        for attempt in self.artifact_attempts(Some(artifact_id))? {
            if attempt.id == kept.attempt
                && attempt.chat_id.as_deref() == Some(chat_id)
                && !revisions::waits_on(&self.connection, &attempt.id)?
            {
                return Ok(Some(attempt));
            }
        }
        Ok(None)
    }

    /// Refuse where the folder is filled from another version that is unfinished, or holds
    /// changes since: nothing reads it for this one, so going on would leave them out, unsaid.
    pub(super) fn require_own_copy(
        &self,
        attempt_id: &str,
        scratchpad: &Path,
    ) -> Result<(), Error> {
        let record = read_record(&self.connection, attempt_id)?;
        let key = key(&record.attempt);
        let another = read_copy_record(scratchpad, key)
            .filter(|kept| !kept.attempt.is_empty() && kept.attempt != attempt_id)
            .is_some_and(|kept| {
                read_record(&self.connection, &kept.attempt)
                    .is_ok_and(|other| other.attempt.state != ArtifactAttemptState::Finished)
                    || self.design_folder_changed(scratchpad, key)
            });
        if another && copy_folder(scratchpad, key).is_dir() {
            return Err(invalid(format!(
                "the folder holds another unfinished version; run `ticketd design open {key}`. \
                 What you changed stays with that one"
            )));
        }
        Ok(())
    }

    /// Save what changed in the working copy into the unfinished version, and also hand
    /// over the screens in `hand_over` as they are. The attempt keeps its state: a
    /// stopped one stays stopped. Every caller that saves a folder comes here.
    pub fn take_over_design_copy(
        &mut self,
        attempt_id: &str,
        scratchpad: &Path,
        hand_over: &[String],
    ) -> Result<DesignCopy, Error> {
        let _files = self.attachment_backup_lock()?;
        let record = read_record(&self.connection, attempt_id)?;
        let key = key(&record.attempt).to_owned();
        let folder = copy_folder(scratchpad, &key);
        let mut copy = DesignCopy {
            attempt_id: attempt_id.to_owned(),
            folder: folder.clone(),
            saved_at: record.attempt.last_activity_at.clone(),
            ..DesignCopy::default()
        };
        let Some(mut design) = record.design.clone() else {
            return Ok(copy);
        };
        if let Some(unknown) = hand_over
            .iter()
            .find(|id| !design.screens.iter().any(|screen| screen.id == **id))
        {
            return Err(invalid(format!("the Design plans no screen '{unknown}'")));
        }
        let kept = read_copy_record(scratchpad, &key);
        // A finished attempt takes nothing, and a folder filled from another is its own.
        if record.attempt.state == ArtifactAttemptState::Finished
            || kept
                .as_ref()
                .is_some_and(|kept| !kept.attempt.is_empty() && kept.attempt != attempt_id)
            || !fs::symlink_metadata(&folder).is_ok_and(|found| found.is_dir())
        {
            return Ok(copy);
        }
        let mut kept = kept.unwrap_or_default();
        kept.attempt = attempt_id.to_owned();
        let base = self.attempt_base(&record.attempt)?;
        let held = files(&self.connection, attempt_id)?;
        let saved = saved_members(base.as_ref(), &held);
        let staging = TempDir::new()?;
        let mut scan = scan(&folder, staging.path(), self.attachment_upload_limit()?)?;
        copy.skipped = std::mem::take(&mut scan.skipped);

        // A version that waits is the person's: they choose what they have seen.
        if revisions::waits_on(&self.connection, attempt_id)? {
            let changed = scan.files.iter().filter(|(name, found)| {
                let found = Some(&found.sha256);
                saved.get(name.as_str()).map(|member| &member.sha256) != found
                    && kept.files.get(*name) != found
                    && kept.ignored.get(*name) != found
            });
            copy.skipped
                .extend(changed.map(|(name, _)| skip(name, WAITS)));
            copy.note = told(&copy);
            return Ok(copy);
        }

        // Only the Agent's change: not what is saved already, not what is only behind,
        // and not a difference, which the files below report.
        let only_the_agent_changed = |name: &str, found: &Found, kept: &Record| {
            saved.get(name).is_some_and(|member| {
                member.sha256 != found.sha256 && kept.files.get(name) == Some(&member.sha256)
            })
        };
        // A new list of screens decides which files are pages.
        let mut relisted = false;
        if let Some(found) = scan.files.get(ARTIFACT_DESIGN_MEMBER)
            && (only_the_agent_changed(ARTIFACT_DESIGN_MEMBER, found, &kept)
                // The first list of a Design that does not exist yet.
                || base.is_none() && !saved.contains_key(ARTIFACT_DESIGN_MEMBER))
        {
            let mut bytes = Vec::new();
            File::open(&found.staged)?
                .take(design::MANIFEST_BYTES + 1)
                .read_to_end(&mut bytes)?;
            // A screen the list would lose takes its handed-over page along, so a
            // list with a bad screen, state or flow changes nothing until mended.
            let parsed = design::parse(&bytes, None, &Default::default()).and_then(|next| {
                let lost = next.omitted.iter().find(|omission| {
                    omission.left_out
                        && matches!(
                            omission.list,
                            design::DesignList::Screens
                                | design::DesignList::States
                                | design::DesignList::Flows
                        )
                });
                match lost {
                    Some(lost) => Err(invalid(format!("{} {}", lost.problem, lost.fix))),
                    None => Ok(next),
                }
            });
            match parsed {
                Ok(next) if bytes.len() as u64 <= design::MANIFEST_BYTES => {
                    design = next;
                    relisted = true;
                }
                result => {
                    let reason = result.err().map_or_else(
                        || "is larger than 256 KiB".into(),
                        |error| error.to_string(),
                    );
                    copy.skipped.push(skip(ARTIFACT_DESIGN_MEMBER, reason));
                    scan.files.remove(ARTIFACT_DESIGN_MEMBER);
                }
            }
        }
        let pages: BTreeSet<&str> = design
            .screens
            .iter()
            .map(|screen| screen.destination.file.as_str())
            .collect();
        let texts: Vec<String> = scan
            .files
            .iter()
            .filter(|(name, _)| NAMING.contains(&extension(name).as_str()))
            .filter_map(|(_, found)| fs::read_to_string(&found.staged).ok())
            .collect();

        for named in &scan.folders {
            if names_a_file_in(&texts, named) {
                copy.skipped.push(skip(
                    &format!("{named}/"),
                    "is a folder that a page names: files of a Design lie beside the pages",
                ));
            }
        }

        // Handing a screen over by name settles a difference in its page and in the
        // files every screen shares.
        let asked_pages: BTreeSet<&str> = design
            .screens
            .iter()
            .filter(|screen| hand_over.contains(&screen.id))
            .map(|screen| screen.destination.file.as_str())
            .collect();
        // A file the Agent removed is no longer a difference.
        kept.disputed.retain(|name, _| {
            scan.files.contains_key(name)
                || copy.skipped.iter().any(|skipped| skipped.name == *name)
        });

        let mut changed: BTreeSet<&str> = BTreeSet::new();
        for (name, found) in &scan.files {
            let member = saved.get(name.as_str());
            if member.is_some_and(|member| member.sha256 == found.sha256) {
                kept.files.insert(name.clone(), found.sha256.clone());
                kept.disputed.remove(name);
                continue;
            }
            if let (Some(member), Some(dispute)) = (member, kept.disputed.get(name)) {
                let handed_over = !asked_pages.is_empty()
                    && (asked_pages.contains(name.as_str()) || !pages.contains(name.as_str()));
                let beside = folder.join(format!("{name}{SAVED}"));
                // Saved work that moved again is shown before anything counts.
                let settled = dispute.saved == member.sha256
                    && (dispute.folder != found.sha256
                        || handed_over
                        || fs::symlink_metadata(beside)
                            .is_err_and(|error| error.kind() == io::ErrorKind::NotFound));
                if settled {
                    kept.disputed.remove(name);
                    changed.insert(name);
                } else {
                    if dispute.saved != member.sha256 {
                        self.dispute(&folder, member, &found.sha256, &mut kept)?;
                    }
                    copy.differing.push(name.clone());
                }
                continue;
            }
            let last = kept.files.get(name);
            if member.is_some() && last == Some(&found.sha256) {
                // The Agent did not touch it; the saved work moved on.
                continue;
            }
            if let Some(member) = member {
                if last == Some(&member.sha256) {
                    changed.insert(name);
                } else {
                    self.dispute(&folder, member, &found.sha256, &mut kept)?;
                    copy.differing.push(name.clone());
                }
            } else if relisted && name == ARTIFACT_DESIGN_MEMBER
                || pages.contains(name.as_str())
                || ASSETS.contains(&extension(name).as_str())
                    && texts.iter().any(|text| text.contains(name.as_str()))
            {
                changed.insert(name);
            } else if last != Some(&found.sha256) {
                kept.ignored.insert(name.clone(), found.sha256.clone());
                copy.unknown.push(name.clone());
            }
        }

        let has = |name: &str| changed.contains(name) || saved.contains_key(name);
        let shared: BTreeSet<&str> = saved
            .keys()
            .copied()
            .chain(changed.iter().copied())
            .filter(|name| *name != ARTIFACT_DESIGN_MEMBER && !pages.contains(name))
            .collect();
        let delivered = delivered_parts(&self.connection, attempt_id)?;
        let mut parts: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for screen in &design.screens {
            let page = screen.destination.file.as_str();
            let asked = hand_over.contains(&screen.id) && !delivered.contains(&screen.id);
            if has(page) && (asked || changed.contains(page)) {
                let names = parts.entry(&screen.id).or_default();
                names.insert(page);
                names.extend(&shared);
            }
        }
        // A changed file that no screen opens, such as a stylesheet.
        let loose: BTreeSet<&str> = changed
            .iter()
            .copied()
            .filter(|name| shared.contains(name))
            .collect();
        if !loose.is_empty() {
            parts.entry(COUNTED_PART).or_default().extend(loose);
        }

        if !parts.is_empty() || relisted {
            let root = self.attachment_directory()?;
            let mut names: BTreeSet<&str> = parts.values().flatten().copied().collect();
            if relisted {
                names.insert(ARTIFACT_DESIGN_MEMBER);
            }
            let mut incoming = Vec::with_capacity(names.len());
            for name in names {
                incoming.push(
                    match (changed.contains(name) || relisted && name == ARTIFACT_DESIGN_MEMBER)
                        .then(|| scan.files.get(name))
                        .flatten()
                    {
                        Some(found) => {
                            let role = saved.get(name).map_or_else(
                                || {
                                    if name == ARTIFACT_DESIGN_MEMBER {
                                        design::DESIGN_ROLE.to_owned()
                                    } else if matches!(extension(name).as_str(), "html" | "htm") {
                                        "page".to_owned()
                                    } else {
                                        "asset".to_owned()
                                    }
                                },
                                |member| member.role.clone(),
                            );
                            let member = NewArtifactMember {
                                name: Some(name.to_owned()),
                                role,
                                source: ArtifactSource::Path(found.staged.clone()),
                            };
                            self.hold(&root, &member, &held, base.as_ref())?
                        }
                        None => Incoming {
                            member: (*saved.get(name).ok_or_else(|| {
                                invalid(format!("the unfinished version holds no '{name}'"))
                            })?)
                            .clone(),
                            folder: None,
                            existing: false,
                        },
                    },
                );
            }
            let mut published = Vec::new();
            let written = write_scope::run(&self.connection, |tx| {
                let now = read_record(tx, attempt_id)?;
                require_open(&now.attempt)?;
                let mut moved = false;
                for next in &incoming {
                    moved |= Self::keep(tx, &root, attempt_id, next, &mut published)?;
                }
                if moved {
                    attachments::sync_directory(&root)?;
                }
                if relisted {
                    tx.execute(
                        "UPDATE artifact_attempts SET design = ?2, total = NULL WHERE id = ?1",
                        params![attempt_id, serde_json::to_string(&design)?],
                    )?;
                    for gone in delivered_parts(tx, attempt_id)? {
                        if gone != COUNTED_PART
                            && gone != CONVERTED_PART
                            && !design.screens.iter().any(|screen| screen.id == gone)
                        {
                            tx.execute(
                                "DELETE FROM artifact_attempt_parts WHERE attempt_id=?1 AND part=?2",
                                params![attempt_id, gone],
                            )?;
                        }
                    }
                }
                for (part, names) in &parts {
                    for name in names {
                        tx.execute(
                            "INSERT OR IGNORE INTO artifact_attempt_parts(attempt_id, part, name)
                             VALUES (?1, ?2, ?3)",
                            params![attempt_id, part, name],
                        )?;
                    }
                }
                // Stopped work stays stopped; only work being written counts as activity.
                tx.execute(
                    "UPDATE artifact_attempts
                     SET last_activity_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                     WHERE id = ?1 AND state = 'writing'",
                    [attempt_id],
                )?;
                Ok::<_, Error>(read_record(tx, attempt_id)?.attempt.last_activity_at)
            });
            match written {
                Ok(at) => copy.saved_at = at,
                Err(error) => {
                    for folder in published {
                        if let Err(error) = fs::remove_dir_all(folder) {
                            tracing::warn!(%error, "Could not remove an unsaved attempt file");
                        }
                    }
                    return Err(error);
                }
            }
            self.drop_folders(&root, held.iter().map(|member| member.file_id.clone()));
        }
        for name in &changed {
            if let Some(found) = scan.files.get(*name) {
                kept.files.insert((*name).to_owned(), found.sha256.clone());
            }
            copy.saved.push((*name).to_owned());
        }
        write_record(scratchpad, &key, &kept)?;
        copy.screens = delivered_screens(&design, &delivered_parts(&self.connection, attempt_id)?);
        copy.note = told(&copy);
        Ok(copy)
    }

    /// The attempts that have a working copy in this scratchpad and can still take work.
    fn design_copies(&self, scratchpad: &Path) -> Vec<(String, Record)> {
        copy_keys(scratchpad)
            .into_iter()
            .filter_map(|key| {
                let record = read_copy_record(scratchpad, &key)?;
                let attempt = read_record(&self.connection, &record.attempt).ok()?.attempt;
                (attempt.state != ArtifactAttemptState::Finished && self::key(&attempt) == key)
                    .then_some((key, record))
            })
            .collect()
    }

    /// Take every working copy of a scratchpad over, as at the end of a turn. One that
    /// cannot be saved stays in its folder and does not stop the others.
    pub fn take_over_design_copies(&mut self, scratchpad: &Path) {
        for (key, record) in self.design_copies(scratchpad) {
            let taken = self
                .take_over_design_copy(&record.attempt, scratchpad, &[])
                .and_then(|copy| self.discard_if_nothing_new(&key, &copy));
            if let Err(error) = taken {
                tracing::warn!(
                    attempt_id = record.attempt,
                    error_kind = error.kind().code(),
                    "could not save a working copy"
                );
            }
        }
    }

    /// Whether a working copy holds something that is saved nowhere else, whatever became
    /// of the version it was filled from.
    pub fn design_copies_hold_unsaved_work(&self, scratchpad: &Path) -> bool {
        copy_keys(scratchpad).iter().any(|key| {
            // A record that cannot be read vouches for no file.
            let record = read_copy_record(scratchpad, key).unwrap_or_default();
            let current = self.current_digests(key);
            // Before a New Design has a screen, what ticketd does not know is its work.
            let unmade = read_record(&self.connection, &record.attempt).is_ok_and(|found| {
                found.attempt.artifact_id.is_none()
                    && found.attempt.state != ArtifactAttemptState::Finished
                    && found.attempt.done == 0
            });
            let Ok(entries) = fs::read_dir(copy_folder(scratchpad, key)) else {
                // Cleared already, or unreadable: then removing it could lose work.
                return copy_folder(scratchpad, key).exists();
            };
            entries.flatten().any(|entry| {
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    return false;
                };
                if name.starts_with('.') || name.ends_with(SAVED) {
                    return false;
                }
                if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
                    return false;
                }
                let found = path_digest(&entry.path());
                found.is_none()
                    || record.disputed.contains_key(name)
                    || found.as_ref() != record.files.get(name)
                        && (unmade || found.as_ref() != record.ignored.get(name))
                        && found.as_ref() != current.get(name)
            })
        })
    }

    /// What a Chat's Agent is told about the Design work it left unfinished.
    pub fn design_copy_reminder(&self, chat_id: &str) -> Result<Option<String>, Error> {
        let mut lines = Vec::new();
        for attempt in self.artifact_attempts(None)? {
            if attempt.chat_id.as_deref() != Some(chat_id)
                || attempt.artifact_type != ArtifactType::Design
                || attempt.done == 0
                // The person decides about it; nobody else goes on with it.
                || revisions::waits_on(&self.connection, &attempt.id)?
            {
                continue;
            }
            let screens: Vec<String> = self
                .artifact_attempt(&attempt.id)?
                .parts
                .into_iter()
                .filter(|part| part.delivered)
                .map(|part| part.screen.id)
                .collect();
            let open = if crate::design_messages::is_new_attempt(&self.connection, &attempt.id)? {
                "design open"
            } else {
                "artifact attempt continue"
            };
            lines.push(format!(
                "Design work of this Chat is saved and unfinished: attempt {id}, screens {screens}, \
                 last saved {at}. To go on, run `ticketd {open} {id}`: it puts \
                 your copy back in your scratchpad. Check those screens before you change more.",
                id = attempt.id,
                screens = screens.join(", "),
                at = attempt.last_activity_at,
            ));
        }
        Ok((!lines.is_empty()).then(|| lines.join("\n")))
    }
}
