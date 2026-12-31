//! Several programs with one end. [`crate::OwnedChild`] ends everything when its first program exits.
//! In a group, a program that another one started may outlive it, until the group itself ends.

use std::{io, process::ExitStatus};

use tokio::process::{ChildStderr, ChildStdin, ChildStdout, Command};

#[cfg(windows)]
use process_wrap::tokio::ChildWrapper;

/// Dropping the group ends every program in it, and so does the end of this process.
pub struct OwnedGroup {
    #[cfg(unix)]
    guardian: crate::owned::Guardian,
    // Two nested jobs: ending closes the inner one, and the outer one still counts what is left.
    // Declared in the order in which they have to be closed.
    #[cfg(windows)]
    inner: win32job::Job,
    #[cfg(windows)]
    outer: win32job::Job,
}

/// One program of a group. Dropping this ends nothing.
pub struct GroupChild {
    #[cfg(unix)]
    child: tokio::process::Child,
    #[cfg(windows)]
    child: Box<dyn ChildWrapper>,
}

impl OwnedGroup {
    #[cfg(unix)]
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            guardian: crate::owned::Guardian::spawn()?,
        })
    }

    #[cfg(windows)]
    pub fn new() -> io::Result<Self> {
        let job = || {
            let mut limits = win32job::ExtendedLimitInfo::new();
            limits.limit_kill_on_job_close();
            win32job::Job::create_with_limit_info(&limits).map_err(io::Error::other)
        };
        Ok(Self {
            inner: job()?,
            outer: job()?,
        })
    }

    #[cfg(unix)]
    pub fn spawn(&self, mut command: Command) -> io::Result<GroupChild> {
        let child = command
            .process_group(self.guardian.group.as_raw_pid())
            .spawn()?;
        Ok(GroupChild { child })
    }

    #[cfg(windows)]
    pub fn spawn(&self, command: Command) -> io::Result<GroupChild> {
        use process_wrap::tokio::{CommandWrap, CreationFlags, JobObject};
        use windows::Win32::System::Threading::CREATE_NO_WINDOW;

        // `JobObject` is what keeps the program suspended until it is in both jobs.
        let child = CommandWrap::from(command)
            .wrap(CreationFlags(CREATE_NO_WINDOW))
            .wrap(JobObject)
            .spawn_with(|command| {
                let child = command.spawn()?;
                let process = child
                    .raw_handle()
                    .ok_or_else(|| io::Error::other("missing suspended child process handle"))?;
                // The first program makes the second job a child of the first one.
                for job in [&self.outer, &self.inner] {
                    job.assign_process(process as isize)
                        .map_err(io::Error::other)?;
                }
                Ok(child)
            })?;
        Ok(GroupChild { child })
    }

    /// End every program that any of them started, and return when none is left.
    #[cfg(unix)]
    pub async fn end(mut self) -> io::Result<()> {
        self.guardian.kill()?;
        self.guardian.child.wait().await?;
        Ok(())
    }

    /// End every program that any of them started, and return when none is left.
    #[cfg(windows)]
    pub async fn end(self) -> io::Result<()> {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

        let Self { inner, outer } = self;
        let ending: Vec<Pid> = outer
            .query_process_id_list()
            .map_err(io::Error::other)?
            .into_iter()
            .map(Pid::from)
            .collect();
        drop(inner);
        crate::owned::wait_for_empty_job(|| {
            outer
                .query_basic_and_io_accounting_info()
                .map(|accounting| accounting.active_processes)
                .map_err(io::Error::other)
        })
        .await?;
        // A job stops counting a program as soon as it is told to end. Until Windows has taken it
        // apart, which can be seconds later, it still holds its files.
        let mut system = System::new().map_err(io::Error::other)?;
        loop {
            system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&ending),
                true,
                ProcessRefreshKind::nothing(),
            );
            if ending.iter().all(|pid| system.process(*pid).is_none()) {
                return Ok(());
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }
}

impl GroupChild {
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

    /// Wait for this one program, not for what it started.
    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        #[cfg(unix)]
        {
            self.child.wait().await
        }
        #[cfg(windows)]
        {
            self.child.inner_mut().wait().await
        }
    }
}
