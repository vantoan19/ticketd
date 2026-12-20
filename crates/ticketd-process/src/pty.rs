use std::{
    ffi::OsString,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use portable_pty::{Child, ChildKiller, CommandBuilder, MasterPty, native_pty_system};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PtySize {
    pub cols: u16,
    pub rows: u16,
}

#[derive(Debug, Clone)]
pub enum PtyCommand {
    /// Launches the user's normal login shell with their normal environment.
    LoginShell,
    /// Launches an explicit program and argument list inside the PTY.
    Command {
        program: OsString,
        args: Vec<OsString>,
    },
}

#[derive(Debug, Clone)]
pub struct PtySpawnOptions {
    pub command: PtyCommand,
    pub cwd: PathBuf,
    pub size: PtySize,
    pub env_overrides: Vec<(OsString, OsString)>,
    pub env_remove: Vec<OsString>,
}

enum ChildSlot {
    Running(Box<dyn Child + Send + Sync>),
    Exited(u32),
}

/// A PTY-backed process tree owned by `ticketd`.
///
/// Interactive login shells call `setsid()` via `portable-pty`, detaching from any
/// parent process group. `OwnedPty` tracks the spawned session leader PID directly,
/// pairs it on Unix with a dedicated lease-pipe guardian that reaps the entire
/// descendant tree (including nested `setsid` sessions) on host crash, and on
/// Windows assigns the ConPTY child to a `Job` with kill-on-job-close.
/// The PTY input, shared with the reader that answers ConPTY's startup query.
type SharedWriter = Arc<Mutex<Option<Box<dyn Write + Send>>>>;

pub struct OwnedPty {
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    writer: SharedWriter,
    /// Set once ConPTY's startup cursor query has been answered.
    #[cfg(windows)]
    cursor_query_answered: Arc<AtomicBool>,
    child: Mutex<ChildSlot>,
    killer: Mutex<Option<Box<dyn ChildKiller + Send + Sync>>>,
    pid: Option<u32>,
    #[cfg(unix)]
    owner_token: String,
    shell_name: String,
    cleaned: AtomicBool,
    /// Set once `kill` has swept the tree, so `Drop` doesn't walk the process table again.
    killed: AtomicBool,
    #[cfg(unix)]
    guardian: Mutex<Option<PtyGuardian>>,
    #[cfg(windows)]
    job: Mutex<Option<win32job::Job>>,
}

impl OwnedPty {
    /// Spawns a process inside a fresh native PTY and binds OS-level lifetime ownership.
    pub fn spawn(options: PtySpawnOptions) -> io::Result<Self> {
        if !options.cwd.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "terminal working folder does not exist or is not a directory",
            ));
        }

        let size = portable_pty::PtySize {
            rows: options.size.rows.max(1),
            cols: options.size.cols.max(1),
            pixel_width: 0,
            pixel_height: 0,
        };

        let (mut builder, shell_name) = build_command(&options);

        // GUI-launched desktop apps often lack TERM/COLORTERM; provide sane defaults
        // without overriding values the user already configured.
        if builder.get_env("TERM").is_none() {
            builder.env("TERM", "xterm-256color");
        }
        if builder.get_env("COLORTERM").is_none() {
            builder.env("COLORTERM", "truecolor");
        }
        for key in &options.env_remove {
            builder.env_remove(key);
        }
        for (key, value) in &options.env_overrides {
            builder.env(key, value);
        }
        #[cfg(unix)]
        let owner_token = next_owner_token();
        #[cfg(unix)]
        builder.env(OWNER_ENV_KEY, &owner_token);
        builder.cwd(&options.cwd);

        #[cfg(unix)]
        let mut guardian = Some(PtyGuardian::spawn()?);

        let pty_system = native_pty_system();
        let pair = pty_system.openpty(size).map_err(io::Error::other)?;
        let writer = pair.master.take_writer().map_err(io::Error::other)?;
        let mut child = pair
            .slave
            .spawn_command(builder)
            .map_err(io::Error::other)?;
        // Drop the slave handle immediately so closing the child cleanly signals EOF on Unix
        // and ConPTY does not keep an extra handle alive.
        drop(pair.slave);

        let pid = child.process_id();
        let killer = child.clone_killer();

        #[cfg(windows)]
        let job = {
            let mut limits = win32job::ExtendedLimitInfo::new();
            limits.limit_kill_on_job_close();
            let job = win32job::Job::create_with_limit_info(&limits).map_err(io::Error::other)?;
            if let Some(handle) = child.as_raw_handle()
                && let Err(error) = job.assign_process(handle as isize)
            {
                let exited = child.try_wait().ok().flatten().is_some();
                if !exited {
                    let _ = child.kill();
                    return Err(io::Error::other(error));
                }
            }
            Some(job)
        };

        #[cfg(unix)]
        if let Some(pid) = pid
            && let Some(guard) = guardian.as_mut()
            && let Err(error) = guard.arm(pid, &owner_token)
        {
            let _ = child.kill();
            cleanup_unix_tree(pid, &owner_token, rustix::process::Signal::KILL, true);
            return Err(error);
        }

        Ok(Self {
            master: Mutex::new(Some(pair.master)),
            writer: Arc::new(Mutex::new(Some(writer))),
            #[cfg(windows)]
            cursor_query_answered: Arc::new(AtomicBool::new(false)),
            child: Mutex::new(ChildSlot::Running(child)),
            killer: Mutex::new(Some(killer)),
            pid,
            #[cfg(unix)]
            owner_token,
            shell_name,
            cleaned: AtomicBool::new(false),
            killed: AtomicBool::new(false),
            #[cfg(unix)]
            guardian: Mutex::new(guardian),
            #[cfg(windows)]
            job: Mutex::new(job),
        })
    }

    /// Spawns the user's normal login shell in `cwd` at `size`.
    pub fn spawn_login_shell(cwd: impl Into<PathBuf>, size: PtySize) -> io::Result<Self> {
        Self::spawn(PtySpawnOptions {
            command: PtyCommand::LoginShell,
            cwd: cwd.into(),
            size,
            env_overrides: Vec::new(),
            env_remove: Vec::new(),
        })
    }

    /// Short display name for the spawned shell or command (e.g. `zsh`, `cmd.exe`).
    pub fn shell_name(&self) -> &str {
        &self.shell_name
    }

    /// OS process ID of the spawned session leader / ConPTY root child.
    pub fn child_pid(&self) -> Option<u32> {
        self.pid
    }

    /// Clones a blocking byte reader connected to the PTY master output.
    pub fn try_clone_reader(&self) -> io::Result<Box<dyn Read + Send>> {
        let guard = self
            .master
            .lock()
            .map_err(|_| io::Error::other("pty master lock poisoned"))?;
        let master = guard
            .as_ref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "pty already closed"))?;
        let reader = master.try_clone_reader().map_err(io::Error::other)?;
        #[cfg(windows)]
        let reader: Box<dyn Read + Send> = Box::new(AnswerStartupCursorQuery::new(
            reader,
            Arc::clone(&self.writer),
            Arc::clone(&self.cursor_query_answered),
        ));
        Ok(reader)
    }

    /// Writes raw bytes to the PTY master input.
    pub fn write(&self, data: &[u8]) -> io::Result<usize> {
        let mut guard = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("pty writer lock poisoned"))?;
        let writer = guard
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "pty writer closed"))?;
        writer.write(data)
    }

    /// Writes all bytes in `data` to the PTY master input.
    pub fn write_all(&self, data: &[u8]) -> io::Result<()> {
        let mut guard = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("pty writer lock poisoned"))?;
        let writer = guard
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "pty writer closed"))?;
        writer.write_all(data)
    }

    /// Flushes buffered input bytes to the PTY master.
    pub fn flush(&self) -> io::Result<()> {
        let mut guard = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("pty writer lock poisoned"))?;
        let writer = guard
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "pty writer closed"))?;
        writer.flush()
    }

    /// Resizes the PTY window dimensions and delivers `SIGWINCH` / ConPTY resize.
    pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        let guard = self
            .master
            .lock()
            .map_err(|_| io::Error::other("pty master lock poisoned"))?;
        let master = guard
            .as_ref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "pty already closed"))?;
        master
            .resize(portable_pty::PtySize {
                rows: rows.max(1),
                cols: cols.max(1),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(io::Error::other)
    }

    /// Non-blocking exit check returning the exit code once observed.
    pub fn try_wait(&self) -> io::Result<Option<u32>> {
        let mut guard = self
            .child
            .lock()
            .map_err(|_| io::Error::other("pty child lock poisoned"))?;
        match &mut *guard {
            ChildSlot::Exited(code) => Ok(Some(*code)),
            ChildSlot::Running(child) => match child.try_wait()? {
                Some(status) => {
                    let code = status.exit_code();
                    *guard = ChildSlot::Exited(code);
                    Ok(Some(code))
                }
                None => Ok(None),
            },
        }
    }

    /// Waits for the PTY root process to exit and tears down any surviving descendants.
    pub async fn wait(&self) -> io::Result<u32> {
        let code = loop {
            if let Some(code) = self.try_wait()? {
                break code;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        self.cleanup_after_exit().await;
        Ok(code)
    }

    /// Whether the root process has been reaped. Its PID (and process group ID)
    /// may then belong to an unrelated process, so it must not be signalled.
    #[cfg(unix)]
    fn root_reaped(&self) -> bool {
        self.child
            .lock()
            .map(|guard| matches!(&*guard, ChildSlot::Exited(_)))
            .unwrap_or(true)
    }

    /// Requests graceful termination of the PTY process tree (`SIGTERM` on Unix).
    ///
    /// This walks the process table on Unix: call it from a blocking context.
    pub fn terminate(&self) -> io::Result<()> {
        if self.cleaned.load(Ordering::SeqCst) {
            return Ok(());
        }
        #[cfg(unix)]
        if let Some(pid) = self.pid {
            let include_root = !self.root_reaped();
            cleanup_unix_tree(
                pid,
                &self.owner_token,
                rustix::process::Signal::TERM,
                include_root,
            );
        }
        #[cfg(windows)]
        if let Ok(mut guard) = self.killer.lock()
            && let Some(killer) = guard.as_mut()
        {
            killer.kill()?;
        }
        Ok(())
    }

    /// Forcefully kills the PTY process tree, closes master/writer handles, and disarms the guardian.
    ///
    /// This walks the process table on Unix: call it from a blocking context.
    pub fn kill(&self) -> io::Result<()> {
        if self.killed.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        #[cfg_attr(not(unix), allow(unused_variables))]
        let already_cleaned = self.cleaned.swap(true, Ordering::SeqCst);

        #[cfg(unix)]
        {
            // Walk and kill the descendant tree BEFORE closing the PTY master FD,
            // because closing master delivers SIGHUP to the session leader; if it
            // exits first, any nested `setsid` descendants reparent to PID 1 before
            // `ps` snapshots their `ppid`.
            //
            // Once the tree was cleaned after exit, or the root was reaped, the root
            // PID may be recycled: skip it and sweep only processes carrying this
            // PTY's owner token.
            if let Some(pid) = self.pid {
                let include_root = !already_cleaned && !self.root_reaped();
                cleanup_unix_tree(
                    pid,
                    &self.owner_token,
                    rustix::process::Signal::KILL,
                    include_root,
                );
            }
            if let Ok(mut guard) = self.killer.lock()
                && let Some(mut killer) = guard.take()
            {
                let _ = killer.kill();
            }
            self.close_io_handles();
            if let Ok(mut guard) = self.guardian.lock()
                && let Some(mut guardian) = guard.take()
            {
                guardian.disarm_and_reap();
            }
        }

        #[cfg(windows)]
        {
            self.close_io_handles();
            if let Ok(mut guard) = self.killer.lock()
                && let Some(mut killer) = guard.take()
            {
                let _ = killer.kill();
            }
            if let Ok(mut guard) = self.job.lock() {
                drop(guard.take());
            }
        }

        Ok(())
    }

    fn close_io_handles(&self) {
        if let Ok(mut guard) = self.writer.lock() {
            drop(guard.take());
        }
        if let Ok(mut guard) = self.master.lock() {
            drop(guard.take());
        }
    }

    async fn cleanup_after_exit(&self) {
        if self.cleaned.swap(true, Ordering::SeqCst) {
            return;
        }
        self.close_io_handles();

        #[cfg(unix)]
        {
            if let Some(pid) = self.pid {
                // Stop any descendants that kept the slave TTY or working folder open
                // after the root shell exited.
                cleanup_unix_group_only(pid, rustix::process::Signal::KILL);
            }
            if let Ok(mut guard) = self.guardian.lock()
                && let Some(mut guardian) = guard.take()
            {
                guardian.disarm_and_reap();
            }
        }

        #[cfg(windows)]
        {
            if let Ok(mut guard) = self.killer.lock()
                && let Some(mut killer) = guard.take()
            {
                let _ = killer.kill();
            }
            let job = self.job.lock().ok().and_then(|mut guard| guard.take());
            if let Some(job) = job {
                let deadline = std::time::Instant::now() + Duration::from_millis(500);
                while std::time::Instant::now() < deadline {
                    match job.query_basic_and_io_accounting_info() {
                        Ok(info) if info.active_processes == 0 => break,
                        Ok(_) => tokio::time::sleep(Duration::from_millis(10)).await,
                        Err(_) => break,
                    }
                }
                // Dropping `job` with `limit_kill_on_job_close()` kills any lingering descendants.
                drop(job);
            }
        }
    }
}

impl Drop for OwnedPty {
    fn drop(&mut self) {
        if let Err(error) = self.kill() {
            tracing::warn!(%error, "could not terminate owned pty on drop");
        }
        if let Ok(mut guard) = self.child.lock()
            && let ChildSlot::Running(child) = &mut *guard
        {
            match child.try_wait() {
                Ok(Some(status)) => {
                    *guard = ChildSlot::Exited(status.exit_code());
                }
                Ok(None) => {
                    // Best-effort reap after SIGKILL/TerminateProcess to avoid zombies.
                    let _ = child.wait();
                }
                Err(_) => {}
            }
        }
    }
}

fn build_command(options: &PtySpawnOptions) -> (CommandBuilder, String) {
    match &options.command {
        PtyCommand::LoginShell => {
            let builder = CommandBuilder::new_default_prog();
            let shell = builder.get_shell();
            let name = short_program_name(Path::new(&shell), "shell");
            (builder, name)
        }
        PtyCommand::Command { program, args } => {
            let name = short_program_name(Path::new(program), "shell");
            let mut builder = CommandBuilder::new(program);
            builder.args(args);
            (builder, name)
        }
    }
}

fn short_program_name(path: &Path, fallback: &str) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(fallback)
        .to_owned()
}

/// ConPTY opens with a cursor position query (`ESC [ 6 n`, asked because
/// portable-pty creates it with `PSEUDOCONSOLE_INHERIT_CURSOR`) and shows
/// nothing more until it is answered. The reader answers it, so a shell starts
/// whether or not a terminal view is attached yet, and drops it from the
/// output so the view does not answer it a second time. Later queries, from
/// programs in the shell, pass through untouched.
#[cfg(any(windows, test))]
struct AnswerStartupCursorQuery {
    inner: Box<dyn Read + Send>,
    writer: SharedWriter,
    answered: Arc<AtomicBool>,
    seen: usize,
}

#[cfg(any(windows, test))]
impl AnswerStartupCursorQuery {
    const QUERY: &'static [u8] = b"\x1b[6n";
    const REPLY: &'static [u8] = b"\x1b[1;1R";
    /// The query is ConPTY's first output; stop looking after this much.
    const STARTUP_BYTES: usize = 4096;

    fn new(inner: Box<dyn Read + Send>, writer: SharedWriter, answered: Arc<AtomicBool>) -> Self {
        Self {
            inner,
            writer,
            answered,
            seen: 0,
        }
    }
}

#[cfg(any(windows, test))]
impl Read for AnswerStartupCursorQuery {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let read = self.inner.read(buf)?;
            if read == 0 || self.seen >= Self::STARTUP_BYTES || self.answered.load(Ordering::SeqCst)
            {
                return Ok(read);
            }
            self.seen += read;
            let Some(at) = buf[..read]
                .windows(Self::QUERY.len())
                .position(|window| window == Self::QUERY)
            else {
                return Ok(read);
            };
            if self.answered.swap(true, Ordering::SeqCst) {
                return Ok(read);
            }
            if let Ok(mut guard) = self.writer.lock()
                && let Some(writer) = guard.as_mut()
            {
                let _ = writer.write_all(Self::REPLY);
                let _ = writer.flush();
            }
            buf.copy_within(at + Self::QUERY.len()..read, at);
            let left = read - Self::QUERY.len();
            if left > 0 {
                return Ok(left);
            }
            // The chunk held only the query: read on rather than report the end.
        }
    }
}

#[cfg(unix)]
const OWNER_ENV_KEY: &str = "TICKETD_PTY_OWNER";

#[cfg(unix)]
fn next_owner_token() -> String {
    use std::{
        sync::atomic::AtomicU64,
        time::{SystemTime, UNIX_EPOCH},
    };
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("tpty-{}-{seq}-{nanos}", std::process::id())
}

#[cfg(unix)]
const GUARDIAN_SCRIPT: &str = r#"trap '' TERM
IFS= read -r spec || exit 0
set -- $spec
root_pid="$1"
owner_token="$2"
case "$root_pid" in
  ''|*[!0-9]*) exit 0 ;;
esac
IFS= read -r _lease || true
table=$(ps -ax -o pid=,ppid=,pgid= 2>/dev/null || true)
pids=" $root_pid "
pgids=" $root_pid "
if [ -n "$owner_token" ]; then
  if [ -d /proc ]; then
    for envf in /proc/[0-9]*/environ; do
      [ -r "$envf" ] || continue
      if tr '\0' '\n' < "$envf" 2>/dev/null | grep -Fxq "TICKETD_PTY_OWNER=$owner_token"; then
        ep=${envf#/proc/}
        ep=${ep%/environ}
        case "$pids" in
          *" $ep "*) ;;
          *) pids="$pids$ep " ;;
        esac
      fi
    done
  fi
  env_table=$(ps axewwo pid=,command= 2>/dev/null || true)
  if [ -n "$env_table" ]; then
    while read -r ep rest; do
      [ -n "$ep" ] || continue
      case " $rest " in
        *" TICKETD_PTY_OWNER=$owner_token "*)
          case "$pids" in
            *" $ep "*) ;;
            *) pids="$pids$ep " ;;
          esac
          ;;
      esac
    done <<EOF
$env_table
EOF
  fi
fi
changed=1
while [ "$changed" = 1 ]; do
  changed=0
  while read -r p pp pg; do
    [ -n "$p" ] || continue
    case "$pids" in
      *" $pp "*|*" $p "*)
        case "$pids" in
          *" $p "*) ;;
          *) pids="$pids$p "; changed=1 ;;
        esac
        case "$pgids" in
          *" $pg "*) ;;
          *) [ "$pg" -gt 1 ] 2>/dev/null && pgids="$pgids$pg " && changed=1 ;;
        esac
        ;;
    esac
    case "$pgids" in
      *" $pg "*)
        case "$pids" in
          *" $p "*) ;;
          *) pids="$pids$p "; changed=1 ;;
        esac
        ;;
    esac
  done <<EOF
$table
EOF
done
for pg in $pgids; do
  [ "$pg" -gt 1 ] 2>/dev/null && [ "$pg" != "$$" ] && kill -s KILL -- "-$pg" 2>/dev/null || true
done
for p in $pids; do
  [ "$p" -gt 1 ] 2>/dev/null && [ "$p" != "$$" ] && kill -s KILL -- "$p" 2>/dev/null || true
done"#;

#[cfg(unix)]
struct PtyGuardian {
    child: std::process::Child,
    lease: Option<std::process::ChildStdin>,
    disarmed: bool,
}

#[cfg(unix)]
impl PtyGuardian {
    fn spawn() -> io::Result<Self> {
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};

        let mut child = Command::new("/bin/sh")
            .env_clear()
            .env("PATH", "/bin:/usr/bin")
            .args(["-c", GUARDIAN_SCRIPT])
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;

        let lease = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("missing pty guardian lease pipe"))?;

        Ok(Self {
            child,
            lease: Some(lease),
            disarmed: false,
        })
    }

    fn arm(&mut self, root_pid: u32, owner_token: &str) -> io::Result<()> {
        let Some(lease) = self.lease.as_mut() else {
            return Err(io::Error::other("pty guardian lease missing"));
        };
        writeln!(lease, "{root_pid} {owner_token}")?;
        lease.flush()
    }

    fn disarm_and_reap(&mut self) {
        if self.disarmed {
            return;
        }
        self.disarmed = true;
        // Kill the guardian before closing the lease pipe so it does not act on
        // an already-cleaned or potentially recycled PID.
        let _ = self.child.kill();
        drop(self.lease.take());
        let _ = self.child.wait();
    }
}

#[cfg(unix)]
impl Drop for PtyGuardian {
    fn drop(&mut self) {
        self.disarm_and_reap();
    }
}

#[cfg(unix)]
fn cleanup_unix_group_only(root_pid: u32, signal: rustix::process::Signal) {
    let Ok(raw_root) = i32::try_from(root_pid) else {
        return;
    };
    if raw_root <= 1 {
        return;
    }
    let self_pid = i32::try_from(std::process::id()).unwrap_or(0);
    let self_pgid = rustix::process::getpgrp().as_raw_nonzero().get();
    if raw_root == self_pid || raw_root == self_pgid {
        return;
    }
    if let Some(pgid) = rustix::process::Pid::from_raw(raw_root) {
        let _ = rustix::process::kill_process_group(pgid, signal);
    }
}

#[cfg(unix)]
fn cleanup_unix_tree(
    root_pid: u32,
    owner_token: &str,
    signal: rustix::process::Signal,
    include_root: bool,
) {
    use std::collections::HashSet;

    let Ok(raw_root) = i32::try_from(root_pid) else {
        return;
    };
    if raw_root <= 1 {
        return;
    }
    let self_pid = i32::try_from(std::process::id()).unwrap_or(0);
    let self_pgid = rustix::process::getpgrp().as_raw_nonzero().get();

    let mut rows = Vec::new();
    if let Ok(output) = std::process::Command::new("ps")
        .args(["-ax", "-o", "pid=,ppid=,pgid="])
        .output()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            let mut parts = line.split_whitespace();
            let (Some(p), Some(pp), Some(pg)) = (parts.next(), parts.next(), parts.next()) else {
                continue;
            };
            if let (Ok(p), Ok(pp), Ok(pg)) =
                (p.parse::<i32>(), pp.parse::<i32>(), pg.parse::<i32>())
            {
                rows.push((p, pp, pg));
            }
        }
    }

    let mut pids = HashSet::new();
    let mut pgids = HashSet::new();
    if include_root && raw_root != self_pid {
        pids.insert(raw_root);
    }
    if include_root && raw_root != self_pgid {
        pgids.insert(raw_root);
    }

    let needle = format!("{OWNER_ENV_KEY}={owner_token}");
    if let Ok(entries) = std::fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(pid_num) = name.to_str().and_then(|s| s.parse::<i32>().ok()) else {
                continue;
            };
            if pid_num <= 1 || pid_num == self_pid {
                continue;
            }
            if let Ok(bytes) = std::fs::read(entry.path().join("environ"))
                && bytes.split(|&b| b == 0).any(|var| var == needle.as_bytes())
            {
                pids.insert(pid_num);
            }
        }
    }
    if let Ok(output) = std::process::Command::new("ps")
        .args(["axewwo", "pid=,command="])
        .output()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            let trimmed = line.trim_start();
            let Some((pid_str, rest)) = trimmed.split_once(char::is_whitespace) else {
                continue;
            };
            let Ok(pid_num) = pid_str.parse::<i32>() else {
                continue;
            };
            if pid_num > 1
                && pid_num != self_pid
                && rest.split_whitespace().any(|tok| tok == needle)
            {
                pids.insert(pid_num);
            }
        }
    }

    let mut changed = true;
    while changed {
        changed = false;
        for &(p, pp, pg) in &rows {
            if pids.contains(&pp) || pids.contains(&p) || pgids.contains(&pg) {
                if p > 1 && p != self_pid && pids.insert(p) {
                    changed = true;
                }
                if pg > 1 && pg != self_pgid && pgids.insert(pg) {
                    changed = true;
                }
            }
        }
    }

    for pg in pgids {
        if let Some(pid) = rustix::process::Pid::from_raw(pg) {
            let _ = rustix::process::kill_process_group(pid, signal);
        }
    }
    for p in pids {
        if let Some(pid) = rustix::process::Pid::from_raw(p) {
            let _ = rustix::process::kill_process(pid, signal);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::{process::Command, thread, time::Duration};

    use super::cleanup_unix_tree;

    fn alive(child: &mut std::process::Child) -> bool {
        thread::sleep(Duration::from_millis(100));
        child.try_wait().unwrap().is_none()
    }

    // After a shell is reaped its PID can be reused. Closing its tab must then
    // leave whatever process now holds that PID alone.
    #[test]
    fn a_reaped_root_pid_is_not_signalled() {
        let mut stranger = Command::new("sleep").arg("30").spawn().unwrap();
        cleanup_unix_tree(
            stranger.id(),
            "token-of-a-closed-pty",
            rustix::process::Signal::KILL,
            false,
        );
        assert!(alive(&mut stranger), "an unrelated process was killed");

        cleanup_unix_tree(
            stranger.id(),
            "token-of-a-closed-pty",
            rustix::process::Signal::KILL,
            true,
        );
        assert!(!alive(&mut stranger), "a live root must still be killed");
    }
}

#[cfg(test)]
mod cursor_query_tests {
    #![allow(clippy::unwrap_used)]

    use std::{
        io::{Cursor, Read, Write},
        sync::{Arc, Mutex, atomic::AtomicBool},
    };

    use super::AnswerStartupCursorQuery;

    struct Shared(Arc<Mutex<Vec<u8>>>);
    impl Write for Shared {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn read_all(output: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let input = Arc::new(Mutex::new(Vec::new()));
        let writer: Box<dyn Write + Send> = Box::new(Shared(Arc::clone(&input)));
        let mut reader = AnswerStartupCursorQuery::new(
            Box::new(Cursor::new(output.to_vec())),
            Arc::new(Mutex::new(Some(writer))),
            Arc::new(AtomicBool::new(false)),
        );
        let mut shown = Vec::new();
        reader.read_to_end(&mut shown).unwrap();
        let answered = input.lock().unwrap().clone();
        (shown, answered)
    }

    // ConPTY waits for an answer to its opening cursor query before it shows
    // the shell; the view must not see that query and answer it again.
    #[test]
    fn the_startup_cursor_query_is_answered_once_and_hidden() {
        let (shown, answered) = read_all(b"\x1b[6nC:\\> ready \x1b[6n");
        assert_eq!(answered, b"\x1b[1;1R");
        assert_eq!(shown, b"C:\\> ready \x1b[6n");

        let (shown, answered) = read_all(b"\x1b[6n");
        assert_eq!(answered, b"\x1b[1;1R");
        assert!(shown.is_empty());

        let (shown, answered) = read_all(b"plain output");
        assert!(answered.is_empty());
        assert_eq!(shown, b"plain output");
    }
}
