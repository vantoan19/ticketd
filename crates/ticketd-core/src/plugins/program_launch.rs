use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fs, io,
    path::{Path, PathBuf},
    process::Stdio,
};

use ticketd_process::{OwnedChild, terminal};
use tokio::process::Command;

use super::{Given, ProgramDescriptor, SignInField};
use crate::keys::Redactions;

pub(super) fn inherited_env(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    crate::source::inherited_env(&name)
        || name.starts_with("XDG_")
        || matches!(
            name.as_str(),
            "APPDATA"
                | "LOCALAPPDATA"
                | "PROGRAMDATA"
                | "PROGRAMFILES"
                | "PROGRAMFILES(X86)"
                | "SYSTEMDRIVE"
                | "COMSPEC"
                | "PATHEXT"
                | "HOMEDRIVE"
                | "HOMEPATH"
                | "USERNAME"
                | "TZ"
                | "NODE_EXTRA_CA_CERTS"
                | "SSL_CERT_FILE"
                | "SSL_CERT_DIR"
                | "REQUESTS_CA_BUNDLE"
        )
}

pub(super) fn values(fields: &[SignInField], given: Given<'_>) -> BTreeMap<String, String> {
    fields
        .iter()
        .filter_map(|field| {
            let values = if field.secret {
                given.secrets
            } else {
                given.settings
            };
            Some((field.key.clone(), values.get(&field.key)?.clone()))
        })
        .collect()
}

fn resolve(command: &str, root: &Path, path: &OsStr) -> io::Result<PathBuf> {
    let candidate = |path: &Path| {
        #[cfg(windows)]
        {
            if path.extension().is_none() {
                return ["exe", "cmd", "bat"]
                    .into_iter()
                    .map(|ext| path.with_extension(ext))
                    .find(|candidate| terminal::is_executable(candidate));
            }
            if !path.extension().and_then(OsStr::to_str).is_some_and(|ext| {
                ["exe", "cmd", "bat"]
                    .iter()
                    .any(|known| ext.eq_ignore_ascii_case(known))
            }) {
                return None;
            }
        }
        terminal::is_executable(path).then(|| path.to_path_buf())
    };
    let found = if let Some(relative) = command.strip_prefix("./") {
        candidate(&root.join(relative))
            .and_then(|path| super::paths::inside(root, path.strip_prefix(root).ok()?).ok())
    } else {
        std::env::split_paths(path)
            .filter(|dir| dir.is_absolute())
            .find_map(|dir| candidate(&dir.join(command)))
    };
    found
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "could not find the plugin command"))
}

#[cfg(test)]
pub(super) fn terminal_path() -> OsString {
    std::env::var_os("PATH").unwrap_or_default()
}

#[cfg(not(test))]
pub(super) fn terminal_path() -> OsString {
    let terminal = terminal::cached_terminal_path();
    #[cfg(windows)]
    let terminal = terminal.or_else(|| {
        let path = terminal::fetch_terminal_path()?;
        terminal::remember_terminal_path(&path);
        Some(path)
    });
    let environment = std::env::var_os("PATH");
    let directories = terminal
        .as_deref()
        .map(OsStr::new)
        .into_iter()
        .chain(environment.as_deref())
        .flat_map(std::env::split_paths)
        .filter(|directory| directory.is_absolute());
    std::env::join_paths(directories).unwrap_or_default()
}

pub(super) fn expand(text: &str, root: &str, data: &str) -> String {
    let mut remaining = text;
    let mut expanded = String::new();
    while let Some((prefix, suffix)) = remaining.split_once("${") {
        expanded.push_str(prefix);
        if let Some(rest) = suffix.strip_prefix("PLUGIN_ROOT}") {
            expanded.push_str(root);
            remaining = rest;
        } else if let Some(rest) = suffix.strip_prefix("PLUGIN_DATA}") {
            expanded.push_str(data);
            remaining = rest;
        } else {
            expanded.push_str("${");
            remaining = suffix;
        }
    }
    expanded.push_str(remaining);
    expanded
}

pub(super) struct Launch {
    command: PathBuf,
    args: Vec<String>,
    cwd: PathBuf,
    env: BTreeMap<OsString, OsString>,
}

impl Launch {
    pub(super) fn resolve(
        descriptor: &ProgramDescriptor,
        root: &Path,
        data: &Path,
        terminal_path: &OsStr,
        values: &BTreeMap<String, String>,
        redactions: &Redactions,
    ) -> io::Result<Self> {
        let utf8_path = || io::Error::other("plugin paths must use Unicode");
        let root_text = root.to_str().ok_or_else(utf8_path)?;
        let data_text = data.to_str().ok_or_else(utf8_path)?;
        let expand = |text: &str| expand(text, root_text, data_text);
        let command = resolve(&descriptor.command, root, terminal_path)?;
        let cwd = descriptor
            .cwd
            .as_deref()
            .map_or_else(|| root.to_path_buf(), |cwd| root.join(expand(cwd)));
        // Only a missing command is reported as not found.
        let cwd = cwd.canonicalize().map_err(io::Error::other)?;
        if !cwd.is_dir() || (!cwd.starts_with(root) && !cwd.starts_with(data)) {
            return Err(io::Error::other(
                "the working folder must be inside the plugin or its data folder",
            ));
        }
        let args: Vec<_> = descriptor.args.iter().map(|arg| expand(arg)).collect();
        if redactions.contains_secret(&serde_json::json!([
            command.to_string_lossy(),
            args,
            cwd.to_string_lossy()
        ])) {
            return Err(io::Error::other(
                "a plugin key cannot be used in the command or working folder",
            ));
        }
        let env_name = |name: OsString| {
            if cfg!(windows) {
                name.to_ascii_uppercase()
            } else {
                name
            }
        };
        let mut env: BTreeMap<_, _> = std::env::vars_os()
            .filter(|(name, _)| name.to_str().is_some_and(inherited_env))
            .map(|(name, value)| (env_name(name), value))
            .collect();
        env.insert("PATH".into(), terminal_path.to_owned());
        env.extend(
            descriptor
                .env
                .iter()
                .map(|(key, value)| (env_name(key.into()), expand(value).into())),
        );
        env.extend(
            values
                .iter()
                .map(|(key, value)| (env_name(key.into()), value.into())),
        );
        env.insert("PLUGIN_ROOT".into(), root.as_os_str().to_owned());
        env.insert("PLUGIN_DATA".into(), data.as_os_str().to_owned());
        Ok(Self {
            command,
            args,
            cwd,
            env,
        })
    }

    pub(super) fn spawn(&self) -> io::Result<OwnedChild> {
        let mut command = Command::new(&self.command);
        command
            .args(&self.args)
            .current_dir(&self.cwd)
            .env_clear()
            .envs(&self.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        OwnedChild::spawn(command)
    }
}

pub(super) fn data_path(registry: &Path, id: &str) -> PathBuf {
    registry.join("plugin-data").join(id)
}

pub(super) fn data_folder(registry: &Path, id: &str) -> io::Result<PathBuf> {
    create_plain_directory(&registry.join("plugin-data"))?;
    let data = data_path(registry, id);
    create_plain_directory(&data)?;
    Ok(data)
}

fn create_plain_directory(path: &Path) -> io::Result<()> {
    match fs::create_dir(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    if path.canonicalize()? != path || !path.is_dir() {
        return Err(io::Error::other(
            "the plugin data folder was moved or replaced",
        ));
    }
    Ok(())
}
