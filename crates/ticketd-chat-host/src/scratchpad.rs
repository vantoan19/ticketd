//! An Agent's scratchpad: one folder per Chat in the computer's temporary area, for
//! files that must not land in the person's project (ADR 0079). Not the Scratchpad
//! whiteboard.
//!
//! This module alone builds the folders' paths. It makes or finds a Chat's folder,
//! says what the Agent is told and which requests in it need no question, and removes
//! it. A folder stays out of backup, sync, export and Git because nothing but this
//! module knows where it is.
//!
//! Layout: `<temp>/<root>/<chat id>/` is the Agent's, and `<temp>/<root>/<chat id>.made`
//! records that ticketd made it, for which Workspace, and when it was last handed out.
//! An Agent whose sandbox closes the system's temporary folder also gets one of its
//! own, beside the root and removed with the scratchpad. Its name is short, because
//! programs make sockets in it and a socket's path may only be about 100 bytes.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use ticketd_core::{FailureKind, SCRATCHPAD_VARIABLE, Workspace};

/// Holds the folder's path for the commands an Agent runs.
pub(crate) const VARIABLE: &str = SCRATCHPAD_VARIABLE;

/// A folder nothing was written in for this long is removed.
const QUIET: Duration = Duration::from_secs(7 * 24 * 60 * 60);

const MARKER: &str = "made";

/// Where the folders are. Other users of the computer share `/tmp` on Linux, so the
/// name is the user's own there and on macOS. Windows' temporary folder already is.
fn root() -> io::Result<PathBuf> {
    let temp = fs::canonicalize(std::env::temp_dir())?;
    // Harnesses and their sandboxes compare real paths, and take no `\\?\` prefix.
    #[cfg(windows)]
    let temp = match temp.to_str().and_then(|path| path.strip_prefix(r"\\?\")) {
        Some(plain) if plain.as_bytes().get(1) == Some(&b':') => PathBuf::from(plain),
        _ => temp,
    };
    #[cfg(unix)]
    let name = format!("ticketd-scratchpads-{}", rustix::process::getuid().as_raw());
    #[cfg(not(unix))]
    let name = "ticketd-scratchpads".to_owned();
    Ok(temp.join(name))
}

/// A Chat ID names one folder directly in the root, never a path.
fn folder_in(root: &Path, chat_id: &str) -> io::Result<PathBuf> {
    let plain = !chat_id.is_empty()
        && chat_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    if !plain {
        return Err(io::Error::other("the Chat ID cannot name a folder"));
    }
    Ok(root.join(chat_id))
}

/// Makes or finds the Chat's folder, again if the system has cleared it, and marks
/// it used. `None` when a folder only the signed-in user can read is not to be had:
/// the Agent then has no scratchpad and asks as usual.
pub(crate) fn ensure(core: &Workspace, chat_id: &str) -> Option<PathBuf> {
    // The ID the Workspace's copies keep, which says whose Chats a folder is for.
    let made = core
        .attachment_workspace_id()
        .map_err(|error| io::Error::other(error.to_string()))
        .and_then(|workspace| ensure_in(&root()?, chat_id, &workspace));
    match made {
        Ok(folder) => Some(folder),
        Err(error) => {
            tracing::warn!(
                chat_id,
                error_kind = ?error.kind(),
                "could not make the Chat's scratchpad"
            );
            None
        }
    }
}

fn ensure_in(root: &Path, chat_id: &str, workspace: &str) -> io::Result<PathBuf> {
    let folder = folder_in(root, chat_id)?;
    private_folder(root)?;
    // What stands in the folder's place inside ticketd's own root is not a folder
    // ticketd made: a link there would lead the Agent's writes elsewhere.
    match fs::symlink_metadata(&folder) {
        Ok(found) if !found.is_dir() => {
            fs::remove_file(&folder).or_else(|_| fs::remove_dir(&folder))?;
        }
        _ => {}
    }
    private_folder(&folder)?;
    let marker = folder.with_extension(MARKER);
    // Removed first: writing through a link planted here would write its target.
    match fs::remove_file(&marker) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    fs::File::create_new(&marker)?.write_all(workspace.as_bytes())?;
    Ok(folder)
}

/// Makes `path`, or checks that what is there is a real folder of this user that
/// nobody else can read. Windows keeps the user's temporary folder private.
fn private_folder(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    match builder.create(path) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
        _ => {}
    }
    let found = fs::symlink_metadata(path)?;
    if !found.is_dir() {
        return Err(io::Error::other("the scratchpad is not a folder"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
        if found.uid() != rustix::process::getuid().as_raw() {
            return Err(io::Error::other("another user owns the scratchpad"));
        }
        if found.mode() & 0o777 != 0o700 {
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}

/// The Chat's folder, if ticketd made one and it is still there.
pub(crate) fn find(chat_id: &str) -> Option<PathBuf> {
    let root = root().ok()?;
    let folder = folder_in(&root, chat_id).ok()?;
    let real = fs::symlink_metadata(&folder).is_ok_and(|found| found.is_dir());
    (real && folder.with_extension(MARKER).exists() && private_folder(&root).is_ok())
        .then_some(folder)
}

/// The folder of the Chat whose live session sent a command. It is made again if the
/// computer cleared it, but never for an Automation run, which has one only when it may
/// write files.
pub fn for_caller(core: &Workspace, chat_id: &str, run: bool) -> Option<PathBuf> {
    find(chat_id).or_else(|| (!run).then(|| ensure(core, chat_id)).flatten())
}

/// Saves what the Chat's working copies of Designs hold, as at the end of a turn.
pub(crate) fn keep_work(core: &mut Workspace, chat_id: &str) {
    if let Some(folder) = find(chat_id) {
        core.take_over_design_copies(&folder);
    }
}

/// The temporary folder of an Agent that has a scratchpad, as `$TMPDIR`. `None` as
/// for `ensure`.
pub(crate) fn temporary(chat_id: &str) -> Option<PathBuf> {
    let made = temporary_in(&root().ok()?, chat_id)
        .and_then(|folder| private_folder(&folder).map(|()| folder));
    match made {
        Ok(folder) => Some(folder),
        Err(error) => {
            tracing::warn!(
                chat_id,
                error_kind = ?error.kind(),
                "could not make the Agent's temporary folder"
            );
            None
        }
    }
}

fn temporary_in(root: &Path, chat_id: &str) -> io::Result<PathBuf> {
    folder_in(root, chat_id)?;
    let temp = root
        .parent()
        .ok_or_else(|| io::Error::other("the scratchpads have no parent folder"))?;
    let end = &chat_id[chat_id.len().saturating_sub(12)..];
    #[cfg(unix)]
    let name = format!("tkt-{}-{end}", rustix::process::getuid().as_raw());
    #[cfg(not(unix))]
    let name = format!("tkt-{end}");
    Ok(temp.join(name))
}

/// The Chat's folder, when it holds a working copy of a Design.
pub(crate) fn with_design_copy(chat_id: &str) -> Option<PathBuf> {
    find(chat_id).filter(|folder| ticketd_core::has_design_copy(folder))
}

/// Removes the Chat's folder, with its Chat, unless it holds work saved nowhere else.
/// Temporary files are not work; the working copy of a Design is.
pub(crate) fn remove(core: &Workspace, chat_id: &str) {
    if let Ok(root) = root() {
        remove_in(&root, chat_id, &|folder| {
            core.design_copies_hold_unsaved_work(folder)
        });
    }
}

fn remove_in(root: &Path, chat_id: &str, unsaved: &dyn Fn(&Path) -> bool) {
    let Ok(folder) = folder_in(root, chat_id) else {
        return;
    };
    let marker = folder.with_extension(MARKER);
    // Only what ticketd made, and only through a root that is still its own.
    if !marker.exists() || private_folder(root).is_err() || unsaved(&folder) {
        return;
    }
    // `remove_dir_all` does not follow a link put in the folder's place.
    if let Ok(temporary) = temporary_in(root, chat_id)
        && let Err(error) = fs::remove_dir_all(temporary)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(
            chat_id,
            error_kind = ?error.kind(),
            "could not remove the Agent's temporary folder"
        );
    }
    let removed = match fs::symlink_metadata(&folder) {
        // Neither follows a link out of the folder.
        Ok(found) if found.is_dir() => fs::remove_dir_all(&folder),
        Ok(_) => fs::remove_file(&folder),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    };
    match removed.and_then(|()| fs::remove_file(&marker)) {
        Ok(()) => {}
        Err(error) => tracing::warn!(
            chat_id,
            error_kind = ?error.kind(),
            "could not remove the Chat's scratchpad"
        ),
    }
}

/// Removes the folders that were quiet for seven days, and those of this Workspace
/// whose Chat is in the trash or deleted. Another Workspace's folder with a copy of a
/// Design stays: only that Workspace knows whether its work is saved.
pub(crate) fn sweep(core: &Workspace) {
    let (Ok(root), Ok(workspace)) = (root(), core.attachment_workspace_id()) else {
        return;
    };
    sweep_in(
        &root,
        &workspace,
        SystemTime::now(),
        |chat_id| match core.chat(chat_id) {
            Ok(chat) => chat.trashed,
            Err(error) => error.kind() == FailureKind::NotFound,
        },
        &|folder| core.design_copies_hold_unsaved_work(folder),
    );
}

fn sweep_in(
    root: &Path,
    workspace: &str,
    now: SystemTime,
    gone: impl Fn(&str) -> bool,
    unsaved: &dyn Fn(&Path) -> bool,
) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let Some(cutoff) = now.checked_sub(QUIET) else {
        return;
    };
    for entry in entries.flatten() {
        let marker = entry.path();
        if marker.extension().is_none_or(|found| found != MARKER) {
            continue;
        }
        let Some(chat_id) = marker.file_stem().and_then(|name| name.to_str()) else {
            continue;
        };
        let ours = fs::read_to_string(&marker).is_ok_and(|found| found == workspace);
        if (ours && gone(chat_id))
            || !(changed_since(&marker, cutoff)
                || changed_since(&marker.with_extension(""), cutoff))
        {
            remove_in(root, chat_id, &|folder| {
                !ours && ticketd_core::has_design_copy(folder) || unsaved(folder)
            });
        }
    }
}

/// Whether `path` or anything in it was written after `cutoff`. Links are not followed.
fn changed_since(path: &Path, cutoff: SystemTime) -> bool {
    let Ok(found) = fs::symlink_metadata(path) else {
        return false;
    };
    if found.modified().is_ok_and(|modified| modified > cutoff) {
        return true;
    }
    found.is_dir()
        && fs::read_dir(path).is_ok_and(|entries| {
            entries
                .flatten()
                .any(|entry| changed_since(&entry.path(), cutoff))
        })
}

/// What the Agent is told, with the Chat's context.
pub(crate) fn instructions(folder: &Path) -> String {
    let folder = folder.display();
    format!(
        "Your scratchpad is the folder {folder} (also in ${VARIABLE}). Put temporary files \
         there, not in the project. You can read and write there without asking; delete a file \
         with a command of its own, `rm \"{folder}/NAME\"`. The computer may clear it at any \
         time, so keep nothing there that is not saved elsewhere."
    )
}

/// Whether `path` names something inside `folder`, through no link that leads out.
pub(crate) fn contains(folder: &Path, path: &Path) -> bool {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
        || fs::symlink_metadata(path).is_ok_and(|found| found.is_symlink())
    {
        return false;
    }
    let Ok(folder) = fs::canonicalize(folder) else {
        return false;
    };
    // The nearest part that exists says where the rest would be written.
    path.ancestors()
        .skip(1)
        .find_map(|parent| fs::canonicalize(parent).ok())
        .is_some_and(|parent| parent.starts_with(&folder))
}

/// Whether a shell command only removes files inside `folder`. Harnesses ask before
/// any `rm`; this one answers itself. Anything it does not fully understand is asked.
pub(crate) fn only_removes_inside(folder: &Path, command: &str) -> bool {
    let Some(words) = words(folder, command) else {
        return false;
    };
    let mut words = words.iter().map(String::as_str).peekable();
    if words.next() != Some("rm") {
        return false;
    }
    while words
        .next_if(|word| matches!(*word, "-f" | "-r" | "-rf" | "-fr" | "-R"))
        .is_some()
    {}
    words.next_if(|word| *word == "--");
    words.peek().is_some()
        // A trailing separator follows a link to a folder.
        && words.all(|word| !word.ends_with(['/', '\\']) && contains(folder, Path::new(word)))
}

/// The words of one plain shell command, or `None` for anything a shell would do more
/// with: substitution, patterns, pipes, several commands. `$TICKETD_SCRATCHPAD` is the
/// one variable read, as ticketd set it.
fn words(folder: &Path, command: &str) -> Option<Vec<String>> {
    let folder = folder.to_str()?;
    let command = command.trim();
    let command = command
        .replace(&format!("${{{VARIABLE}}}/"), &format!("{folder}/"))
        .replace(&format!("${VARIABLE}/"), &format!("{folder}/"));
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    for character in command.chars() {
        match (quote, character) {
            (Some(open), _) if character == open => quote = None,
            (_, '\n' | '\r') => return None,
            (Some('"'), '$' | '`') => return None,
            // Windows paths have backslashes, which only quotes keep.
            (Some('"'), '\\') if !cfg!(windows) => return None,
            (Some(_), _) => word.get_or_insert_default().push(character),
            (None, '"' | '\'') => {
                quote = Some(character);
                word.get_or_insert_default();
            }
            (None, ' ' | '\t') => words.extend(word.take()),
            (
                None,
                '$' | '`' | '\\' | '*' | '?' | '[' | ']' | '{' | '}' | '~' | ';' | '&' | '|' | '<'
                | '>' | '(' | ')' | '#' | '!',
            ) => return None,
            (None, _) => word.get_or_insert_default().push(character),
        }
    }
    words.extend(word);
    quote.is_none().then_some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHAT: &str = "4f0c9d8e-0000-4000-8000-000000000001";

    fn later(days: u64) -> SystemTime {
        SystemTime::now() + Duration::from_secs(days * 24 * 60 * 60)
    }

    #[test]
    fn a_temporary_folder_has_a_short_name_and_goes_with_its_scratchpad() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        ensure_in(&root, CHAT, "workspace").unwrap();
        let temporary = temporary_in(&root, CHAT).unwrap();
        assert_eq!(temporary.parent(), Some(temp.path()));
        let name = temporary.file_name().unwrap().len();
        assert!(name <= 28, "a socket's path must stay short: {name}");
        private_folder(&temporary).unwrap();
        fs::write(temporary.join("left"), "x").unwrap();

        remove_in(&root, CHAT, &|_| false);

        assert!(!temporary.exists());
    }

    #[cfg(unix)]
    #[test]
    fn only_the_signed_in_user_can_read_a_folder_even_after_it_was_opened_up() {
        use std::os::unix::fs::PermissionsExt as _;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let folder = ensure_in(&root, CHAT, "workspace").unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&root), mode(&folder)), (0o700, 0o700));

        fs::set_permissions(&folder, fs::Permissions::from_mode(0o777)).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o777)).unwrap();
        ensure_in(&root, CHAT, "workspace").unwrap();
        assert_eq!((mode(&root), mode(&folder)), (0o700, 0o700));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_planted_in_the_way_is_never_followed() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("project");
        fs::create_dir(&project).unwrap();
        fs::write(project.join("kept"), "kept").unwrap();

        // In the place of the root: no scratchpad.
        let planted = temp.path().join("planted");
        symlink(&project, &planted).unwrap();
        assert!(ensure_in(&planted, CHAT, "workspace").is_err());

        // In the place of a Chat's folder or its marker: replaced.
        let root = temp.path().join("root");
        private_folder(&root).unwrap();
        symlink(&project, root.join(CHAT)).unwrap();
        symlink(project.join("kept"), root.join(format!("{CHAT}.made"))).unwrap();
        let folder = ensure_in(&root, CHAT, "workspace").unwrap();
        assert!(fs::symlink_metadata(folder).unwrap().is_dir());
        assert_eq!(fs::read_to_string(project.join("kept")).unwrap(), "kept");
        assert_eq!(fs::read_dir(&project).unwrap().count(), 1);
    }

    #[test]
    fn a_folder_goes_with_its_chat_or_after_seven_quiet_days() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let folder = ensure_in(&root, CHAT, "mine").unwrap();
        // Not one ticketd made.
        let other = root.join("someone-elses");
        fs::create_dir(&other).unwrap();

        sweep_in(&root, "mine", later(6), |_| false, &|_| false);
        assert!(folder.is_dir(), "six quiet days are not seven");
        // Another Workspace does not know this Chat.
        sweep_in(&root, "theirs", later(0), |_| true, &|_| false);
        assert!(folder.is_dir());
        sweep_in(&root, "mine", later(0), |_| true, &|_| false);
        assert!(!folder.exists(), "its Chat is gone");

        let folder = ensure_in(&root, CHAT, "mine").unwrap();
        sweep_in(&root, "theirs", later(8), |_| false, &|_| false);
        assert!(!folder.exists(), "quiet for more than seven days");
        assert!(other.is_dir());
    }

    #[test]
    fn a_folder_with_unsaved_work_stays() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let folder = ensure_in(&root, CHAT, "mine").unwrap();
        sweep_in(&root, "mine", later(8), |_| true, &|_| true);
        assert!(folder.is_dir());
    }

    #[test]
    fn another_workspace_keeps_a_folder_with_a_copy_of_a_design() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let folder = ensure_in(&root, CHAT, "theirs").unwrap();
        fs::write(folder.join("design-a.copy.json"), "{}").unwrap();

        // It cannot know whether that work is saved, and answers that it is.
        sweep_in(&root, "mine", later(8), |_| true, &|_| false);
        assert!(folder.is_dir());

        sweep_in(&root, "theirs", later(8), |_| false, &|_| false);
        assert!(!folder.exists());
    }

    #[test]
    fn a_file_written_lately_keeps_its_folder() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let folder = ensure_in(&root, CHAT, "mine").unwrap();
        let file = fs::File::create(folder.join("draft")).unwrap();
        file.set_modified(later(5)).unwrap();
        sweep_in(&root, "mine", later(8), |_| false, &|_| false);
        assert!(folder.is_dir());
    }

    #[test]
    fn only_a_plain_removal_inside_the_folder_needs_no_question() {
        let temp = tempfile::tempdir().unwrap();
        // Windows' canonical `\\?\` paths take no `/`, and no harness is given one.
        let base = if cfg!(windows) {
            temp.path().to_owned()
        } else {
            fs::canonicalize(temp.path()).unwrap()
        };
        let folder = base.join("scratch");
        fs::create_dir(&folder).unwrap();
        let inside = folder.join("a b.txt");
        let inside = inside.display();
        for command in [
            format!("rm \"{inside}\""),
            format!("rm -f '{inside}'"),
            format!("rm -rf -- \"{}/sub\"", folder.display()),
            "rm \"$TICKETD_SCRATCHPAD/a.txt\"".to_owned(),
            "rm ${TICKETD_SCRATCHPAD}/a.txt".to_owned(),
        ] {
            // Unquoted Windows paths lose their backslashes, so they are asked.
            if cfg!(windows) && command.contains("${") {
                continue;
            }
            assert!(only_removes_inside(&folder, &command), "{command}");
        }
        let at = folder.display();
        for command in [
            format!("rm \"{at}\""),
            format!("rm -rf \"{at}/\""),
            format!("rm \"{at}/../kept\""),
            "rm kept".to_owned(),
            format!("rm \"{inside}\" /etc/hosts"),
            format!("rm \"{inside}\"; rm -rf ~"),
            format!("rm \"{inside}\" && ls"),
            format!("rm {at}/*"),
            format!("rm \"{at}/$HOME\""),
            format!("mv \"{inside}\" kept"),
            "rm".to_owned(),
            "rm -f".to_owned(),
        ] {
            assert!(!only_removes_inside(&folder, &command), "{command}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_folder_is_still_asked_about() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("scratch");
        let project = temp.path().join("project");
        fs::create_dir(&folder).unwrap();
        fs::create_dir(&project).unwrap();
        symlink(&project, folder.join("out")).unwrap();
        assert!(!contains(&folder, &folder.join("out")));
        assert!(!contains(&folder, &folder.join("out/file")));
        assert!(contains(&folder, &folder.join("new/file")));
    }
}
