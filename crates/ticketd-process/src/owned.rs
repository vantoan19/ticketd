use std::{io, process::ExitStatus};

use tokio::process::{ChildStderr, ChildStdin, ChildStdout, Command};

#[cfg(windows)]
use process_wrap::tokio::ChildWrapper;

pub struct OwnedChild {
    #[cfg(unix)]
    child: tokio::process::Child,
    #[cfg(unix)]
    guardian: Option<Guardian>,
    #[cfg(windows)]
    child: WindowsChild,
    #[cfg(windows)]
    job: win32job::Job,
}

#[cfg(windows)]
enum WindowsChild {
    Running(Box<dyn ChildWrapper>),
    Exited(ExitStatus),
}

#[cfg(windows)]
impl WindowsChild {
    fn running(&mut self) -> Option<&mut dyn ChildWrapper> {
        match self {
            Self::Running(child) => Some(child.as_mut()),
            Self::Exited(_) => None,
        }
    }
}

impl OwnedChild {
    pub fn spawn(command: Command) -> io::Result<Self> {
        Self::spawn_recorded(command, |_| Ok(()))
    }

    /// `record` runs before the program exists, with the process group it will join
    /// (Unix only), so that a durable record of the program can never follow it.
    #[cfg(unix)]
    pub fn spawn_recorded(
        mut command: Command,
        record: impl FnOnce(Option<u32>) -> io::Result<()>,
    ) -> io::Result<Self> {
        let guardian = Guardian::spawn()?;
        record(u32::try_from(guardian.group.as_raw_pid()).ok())?;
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
    pub fn spawn_recorded(
        command: Command,
        record: impl FnOnce(Option<u32>) -> io::Result<()>,
    ) -> io::Result<Self> {
        use process_wrap::tokio::{CommandWrap, CreationFlags, JobObject, KillOnDrop};
        use windows::Win32::System::Threading::CREATE_NO_WINDOW;

        let mut limits = win32job::ExtendedLimitInfo::new();
        limits.limit_kill_on_job_close();
        let job = win32job::Job::create_with_limit_info(&limits).map_err(io::Error::other)?;
        record(None)?;
        // The spawn hook runs while JobObject still has the root suspended. Keep an
        // outer Job handle for accounting because process-wrap's job handle is private.
        let child = CommandWrap::from(command)
            .wrap(KillOnDrop)
            .wrap(CreationFlags(CREATE_NO_WINDOW))
            .wrap(JobObject)
            .spawn_with(|command| {
                let child = command.spawn()?;
                let process = child
                    .raw_handle()
                    .ok_or_else(|| io::Error::other("missing suspended child process handle"))?;
                job.assign_process(process as isize)
                    .map_err(io::Error::other)?;
                Ok(child)
            })?;
        Ok(Self {
            child: WindowsChild::Running(child),
            job,
        })
    }

    pub fn id(&self) -> Option<u32> {
        #[cfg(unix)]
        {
            self.child.id()
        }
        #[cfg(windows)]
        {
            match &self.child {
                WindowsChild::Running(child) => child.id(),
                WindowsChild::Exited(_) => None,
            }
        }
    }

    pub fn stdin(&mut self) -> Option<ChildStdin> {
        #[cfg(unix)]
        {
            self.child.stdin.take()
        }
        #[cfg(windows)]
        {
            self.child.running()?.stdin().take()
        }
    }

    pub fn stdout(&mut self) -> Option<ChildStdout> {
        #[cfg(unix)]
        {
            self.child.stdout.take()
        }
        #[cfg(windows)]
        {
            self.child.running()?.stdout().take()
        }
    }

    pub fn stderr(&mut self) -> Option<ChildStderr> {
        #[cfg(unix)]
        {
            self.child.stderr.take()
        }
        #[cfg(windows)]
        {
            self.child.running()?.stderr().take()
        }
    }

    /// Observe the program's exit without relinquishing ownership of descendants.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        #[cfg(unix)]
        {
            self.child.try_wait()
        }
        #[cfg(windows)]
        {
            match &mut self.child {
                WindowsChild::Running(child) => child.inner_mut().try_wait(),
                WindowsChild::Exited(status) => Ok(Some(*status)),
            }
        }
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
            self.child
                .running()
                .map_or(Ok(()), ChildWrapper::start_kill)
        }
    }

    /// Once the program exits, stop its descendants and wait until none is left. A wait
    /// that is canceled can be called again and asks the same question.
    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        #[cfg(unix)]
        {
            let status = self.child.wait().await?;
            if let Some(guardian) = &mut self.guardian {
                guardian.kill()?;
                guardian.child.wait().await?;
                wait_for_empty_group(guardian.group).await?;
                self.guardian = None;
            }
            Ok(status)
        }
        #[cfg(windows)]
        {
            let status = match &mut self.child {
                WindowsChild::Running(child) => {
                    let status = child.inner_mut().wait().await?;
                    child.start_kill()?;
                    // Accounting may still include an exited root while its handle is open.
                    self.child = WindowsChild::Exited(status);
                    status
                }
                WindowsChild::Exited(status) => *status,
            };
            wait_for_empty_job(|| {
                self.job
                    .query_basic_and_io_accounting_info()
                    .map(|accounting| accounting.active_processes)
                    .map_err(io::Error::other)
            })
            .await?;
            Ok(status)
        }
    }
}

/// The kill only signals the group's members: each stays until it has exited and its
/// parent has reaped it.
#[cfg(unix)]
async fn wait_for_empty_group(group: rustix::process::Pid) -> io::Result<()> {
    use rustix::io::Errno;
    loop {
        match rustix::process::test_kill_process_group(group) {
            Err(Errno::SRCH) => return Ok(()),
            // macOS answers "not permitted" for a group of zombies.
            Ok(()) | Err(Errno::PERM) => {}
            Err(error) => return Err(error.into()),
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

#[cfg(windows)]
async fn wait_for_empty_job(active_processes: impl Fn() -> io::Result<u32>) -> io::Result<()> {
    while active_processes()? != 0 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use std::{cell::Cell, future::ready};

    use super::wait_for_empty_job;

    #[tokio::test]
    async fn job_confirmation_remains_pending_after_canceling_a_wait() {
        let active = Cell::new(1);
        let query = || Ok(active.get());
        for _ in 0..2 {
            tokio::select! {
                biased;
                result = wait_for_empty_job(query) => assert!(result.is_err()),
                () = ready(()) => {}
            }
        }
        active.set(0);
        assert!(wait_for_empty_job(query).await.is_ok());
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
