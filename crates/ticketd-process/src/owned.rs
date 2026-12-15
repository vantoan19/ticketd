use std::{io, process::ExitStatus};

use tokio::process::{ChildStderr, ChildStdin, ChildStdout, Command};

pub struct OwnedChild {
    #[cfg(unix)]
    child: tokio::process::Child,
    #[cfg(unix)]
    guardian: Option<Guardian>,
    #[cfg(windows)]
    child: Box<dyn process_wrap::tokio::ChildWrapper>,
}

impl OwnedChild {
    #[cfg(unix)]
    pub fn spawn(mut command: Command) -> io::Result<Self> {
        let guardian = Guardian::spawn()?;
        let child = command
            .process_group(guardian.group.as_raw_pid())
            .kill_on_drop(true)
            .spawn()?;
        Ok(Self {
            child,
            guardian: Some(guardian),
        })
    }

    #[cfg(windows)]
    pub fn spawn(command: Command) -> io::Result<Self> {
        use process_wrap::tokio::{CommandWrap, CreationFlags, JobObject, KillOnDrop};
        use windows::Win32::System::Threading::CREATE_NO_WINDOW;

        let child = CommandWrap::from(command)
            .wrap(KillOnDrop)
            .wrap(CreationFlags(CREATE_NO_WINDOW))
            .wrap(JobObject)
            .spawn()?;
        Ok(Self { child })
    }

    pub fn id(&self) -> Option<u32> {
        self.child.id()
    }

    pub fn stdin(&mut self) -> Option<ChildStdin> {
        #[cfg(unix)]
        {
            self.child.stdin.take()
        }
        #[cfg(windows)]
        {
            self.child.stdin().take()
        }
    }

    pub fn stdout(&mut self) -> Option<ChildStdout> {
        #[cfg(unix)]
        {
            self.child.stdout.take()
        }
        #[cfg(windows)]
        {
            self.child.stdout().take()
        }
    }

    pub fn stderr(&mut self) -> Option<ChildStderr> {
        #[cfg(unix)]
        {
            self.child.stderr.take()
        }
        #[cfg(windows)]
        {
            self.child.stderr().take()
        }
    }

    /// Observe the program's exit without relinquishing ownership of descendants.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }

    #[cfg(unix)]
    pub fn terminate(&self) -> io::Result<()> {
        self.signal(rustix::process::Signal::TERM)
    }

    #[cfg(unix)]
    fn signal(&self, signal: rustix::process::Signal) -> io::Result<()> {
        self.guardian
            .as_ref()
            .map_or(Ok(()), |guardian| guardian.signal(signal))
    }

    pub fn start_kill(&mut self) -> io::Result<()> {
        #[cfg(unix)]
        {
            self.guardian.as_mut().map_or(Ok(()), Guardian::kill)
        }
        #[cfg(windows)]
        {
            self.child.start_kill()
        }
    }

    /// Once the program exits, stop any descendants that still hold the pipes.
    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        #[cfg(unix)]
        {
            let status = self.child.wait().await?;
            if let Some(guardian) = &mut self.guardian {
                guardian.kill()?;
                guardian.child.wait().await?;
                self.guardian = None;
            }
            Ok(status)
        }
        #[cfg(windows)]
        {
            let status = self.child.inner_mut().wait().await?;
            self.child.start_kill()?;
            self.child.wait().await?;
            Ok(status)
        }
    }
}

#[cfg(unix)]
struct Guardian {
    child: tokio::process::Child,
    group: rustix::process::Pid,
    _lease: ChildStdin,
    killed: bool,
}

#[cfg(unix)]
impl Guardian {
    fn spawn() -> io::Result<Self> {
        use std::process::Stdio;

        // The desktop's lease is independent of the protocol pipe. The guardian
        // leads the group before the program joins it and survives a host crash.
        let mut child = Command::new("/bin/sh")
            .env_clear()
            .args([
                "-c",
                "trap '' TERM\nIFS= read -r lease\nkill -s KILL -- \"-$$\"",
            ])
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let group = child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .and_then(rustix::process::Pid::from_raw)
            .ok_or_else(|| io::Error::other("missing child process group"))?;
        let lease = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("missing child process lease"))?;
        Ok(Self {
            child,
            group,
            _lease: lease,
            killed: false,
        })
    }

    fn kill(&mut self) -> io::Result<()> {
        if !self.killed {
            self.signal(rustix::process::Signal::KILL)?;
            // A later wait must not signal a group already terminating.
            self.killed = true;
        }
        Ok(())
    }

    fn signal(&self, signal: rustix::process::Signal) -> io::Result<()> {
        match rustix::process::kill_process_group(self.group, signal) {
            Ok(()) | Err(rustix::io::Errno::SRCH) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

#[cfg(unix)]
impl Drop for Guardian {
    fn drop(&mut self) {
        // Tokio may have reaped the guardian already after wait(); its group ID
        // can then be reused, so do not signal it again in that case.
        if self.child.id().is_some()
            && let Err(error) = self.kill()
        {
            tracing::warn!(%error, "could not terminate the child process group");
        }
    }
}
