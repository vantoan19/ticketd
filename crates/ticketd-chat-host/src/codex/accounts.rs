use std::io::{self, ErrorKind, Write};
use std::path::PathBuf;

use ticketd_core::CodexAccount;
use tokio::sync::oneshot;
use uuid::Uuid;

use super::{CodexAdapter, CodexSignIn};

/// The device-local account catalog. Codex owns everything under each home.
#[derive(Debug, Clone)]
pub struct CodexAccounts {
    root: PathBuf,
}

impl CodexAccounts {
    pub fn local() -> Option<Self> {
        Some(Self {
            root: directories::BaseDirs::new()?
                .data_local_dir()
                .join("ticketd/agents/codex/accounts"),
        })
    }

    #[cfg(test)]
    pub(super) fn at(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn list(&self) -> io::Result<Vec<CodexAccount>> {
        let dirs = match self.root.read_dir() {
            Ok(dirs) => dirs,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut accounts = Vec::new();
        for dir in dirs {
            let dir = dir?;
            let Some(id) = dir
                .file_name()
                .to_str()
                .and_then(|name| Uuid::parse_str(name).ok())
            else {
                continue;
            };
            if let Some(account) = self.get(id)? {
                accounts.push(account);
            }
        }
        accounts.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        Ok(accounts)
    }

    pub fn get(&self, id: Uuid) -> io::Result<Option<CodexAccount>> {
        let path = self.root.join(id.to_string()).join("name");
        match std::fs::read_to_string(path) {
            Ok(name) => Ok(Some(CodexAccount { id, name })),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(super) fn home(&self, id: Uuid) -> io::Result<PathBuf> {
        let root = self.root.canonicalize()?;
        let expected = root.join(id.to_string()).join("home");
        let home = expected.canonicalize()?;
        if home != expected || !home.is_dir() {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "The Codex account home is invalid",
            ));
        }
        Ok(home)
    }

    /// Publish only after a new process can see Codex's saved sign-in.
    pub async fn add(
        &self,
        adapter: &CodexAdapter,
        name: &str,
        cancel: oneshot::Receiver<()>,
        open_browser: impl FnOnce(&str) -> bool,
    ) -> io::Result<CodexSignIn> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "Enter an account name between 1 and 80 characters.",
            ));
        }

        std::fs::create_dir_all(&self.root)?;
        let id = Uuid::new_v4();
        let dir = self.root.join(id.to_string());
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
        }
        #[cfg(not(unix))]
        std::fs::create_dir(&dir)?;
        let mut pending = PendingAccount {
            dir,
            published: false,
        };
        let dir = &pending.dir;
        std::fs::create_dir(dir.join("home"))?;
        let outcome = adapter
            .clone()
            .with_home(self.home(id)?)
            .sign_in(cancel, open_browser)
            .await;
        if outcome == CodexSignIn::SignedIn {
            // A reader sees either a complete name or the still-unpublished profile.
            let mut file = std::fs::File::create_new(dir.join("pending-name"))?;
            file.write_all(name.as_bytes())?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(dir.join("pending-name"), dir.join("name"))?;
            pending.published = true;
        }
        Ok(outcome)
    }
}

struct PendingAccount {
    dir: PathBuf,
    published: bool,
}

impl Drop for PendingAccount {
    fn drop(&mut self) {
        if !self.published {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}
