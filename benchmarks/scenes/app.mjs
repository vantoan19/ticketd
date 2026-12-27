// Isolated desktop launcher, CDP driver, process sampler, and scratch workspace copies.
// Never touches the person's own Workspace, home directory, or installed ticketd.
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

export const DEFAULT_CDP_PORT = 9461;

export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/**
 * Verifies `targetPath` lies strictly inside `isolatedRoot`. Refuses to proceed otherwise.
 */
export function verifyIsolatedPath(targetPath, isolatedRoot, label = "path") {
  const resolvedRoot = path.resolve(isolatedRoot);
  const resolvedTarget = path.resolve(targetPath);
  const rel = path.relative(resolvedRoot, resolvedTarget);
  if (rel === "" || rel.startsWith("..") || path.isAbsolute(rel)) {
    throw new Error(
      `Refusing to run: ${label} (${resolvedTarget}) is outside isolated root (${resolvedRoot}).`,
    );
  }
  return resolvedTarget;
}

/**
 * Builds an environment strictly isolated to `root` without inheriting any TICKETD_* variables
 * from the caller's shell (which may belong to the user's real desktop or agent Chat).
 */
export function buildIsolatedEnv({
  baseEnv = process.env,
  root,
  workspace,
  home,
  webview,
  agent = false,
  extra = {},
}) {
  const safeWorkspace = verifyIsolatedPath(workspace, root, "workspace");
  const safeHome = verifyIsolatedPath(home, root, "home");
  const safeWebview = verifyIsolatedPath(webview, root, "webview");

  const keep = [
    "SystemRoot",
    "windir",
    "SystemDrive",
    "ComSpec",
    "PATHEXT",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "ProgramData",
    "CommonProgramFiles",
    "PUBLIC",
    "TEMP",
    "TMP",
    "USERNAME",
    "USERDOMAIN",
    "LANG",
    "LC_ALL",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
  ];
  const env = {};
  for (const key of keep) {
    if (baseEnv[key] !== undefined) env[key] = baseEnv[key];
  }
  if (process.platform === "win32") {
    const sysRoot = baseEnv.SystemRoot ?? "C:\\Windows";
    env.PATH = `${sysRoot}\\System32;${sysRoot};C:\\Program Files\\Git\\cmd`;
  } else {
    env.PATH = baseEnv.PATH ?? "/usr/local/bin:/usr/bin:/bin";
  }

  Object.assign(env, {
    USERPROFILE: safeHome,
    HOME: safeHome,
    LOCALAPPDATA: path.join(safeHome, "local"),
    APPDATA: path.join(safeHome, "roaming"),
    XDG_DATA_HOME: path.join(safeHome, "local"),
    XDG_CONFIG_HOME: path.join(safeHome, "roaming"),
    TICKETD_PERF_HOME: safeHome,
    TICKETD_TEST_WORKSPACE: safeWorkspace,
    WEBVIEW2_USER_DATA_FOLDER: safeWebview,
    ...(agent ? { TICKETD_PERF_AGENT: "1" } : {}),
    ...extra,
  });

  // Explicitly ensure no stray TICKETD_CHAT_ID or TICKETD_AUTOMATION_RUN_ID leaked through.
  delete env.TICKETD_CHAT_ID;
  delete env.TICKETD_AUTOMATION_RUN_ID;
  return env;
}

/**
 * Recursively hard-links files from `src` to `dst` (excluding lock files) so restore points
 * see real files without duplicating disk space.
 */
export function hardLinkTree(src, dst) {
  fs.mkdirSync(dst, { recursive: true });
  let count = 0;
  for (const entry of fs.readdirSync(src, { withFileTypes: true })) {
    if (entry.name === ".uploads.lock" || entry.name === ".lock") continue;
    const from = path.join(src, entry.name);
    const to = path.join(dst, entry.name);
    if (entry.isDirectory()) {
      count += hardLinkTree(from, to);
    } else {
      fs.linkSync(from, to);
      count += 1;
    }
  }
  return count;
}

/**
 * Deletes a run directory safely: unlinks junctions/symlinks to shared attachments first so
 * shared files are never walked or deleted.
 */
export function dropRunDir(dir) {
  if (!fs.existsSync(dir)) return;
  for (const name of fs.readdirSync(dir)) {
    const full = path.join(dir, name);
    try {
      if (fs.lstatSync(full).isSymbolicLink()) fs.unlinkSync(full);
    } catch {
      // Ignore already-removed links.
    }
  }
  fs.rmSync(dir, {
    recursive: true,
    force: true,
    maxRetries: 6,
    retryDelay: 300,
  });
}

/**
 * Copies the generated workspace database into an isolated run directory.
 * For ordinary scenes, junctions/symlinks `.attachments` (fast, zero extra disk).
 * For restore-point scenes (`hardLinkAttachments: true`), hard-links every file so the
 * restore-point worker sees a real directory of files.
 */
export function copyRunWorkspace({
  isolatedRoot,
  runLabel,
  sourceWorkspace,
  hardLinkAttachments = false,
}) {
  const runDir = verifyIsolatedPath(
    path.join(isolatedRoot, "runs", runLabel),
    isolatedRoot,
    "runDir",
  );
  dropRunDir(runDir);
  fs.mkdirSync(runDir, { recursive: true });
  const dst = path.join(runDir, "workspace.sqlite3");
  fs.copyFileSync(sourceWorkspace, dst);

  const srcAtt = `${sourceWorkspace}.attachments`;
  const dstAtt = `${dst}.attachments`;
  if (fs.existsSync(srcAtt)) {
    if (hardLinkAttachments) {
      hardLinkTree(srcAtt, dstAtt);
    } else {
      fs.symlinkSync(
        fs.realpathSync(srcAtt),
        dstAtt,
        process.platform === "win32" ? "junction" : "dir",
      );
    }
  }

  const srcRp = `${sourceWorkspace}.restore-points`;
  const dstRp = `${dst}.restore-points`;
  if (hardLinkAttachments && fs.existsSync(srcRp)) {
    hardLinkTree(srcRp, dstRp);
  }

  return { runDir, workspace: dst };
}

export async function attachCdp(
  match,
  { port = DEFAULT_CDP_PORT, waitMs = 30000 } = {},
) {
  const until = Date.now() + waitMs;
  let target = null;
  while (!target && Date.now() < until) {
    const list = await fetch(`http://127.0.0.1:${port}/json/list`).then(
      (res) => res.json(),
      () => [],
    );
    target = list.find(match);
    if (!target) await sleep(25);
  }
  if (!target) {
    throw new Error(`No CDP page matched on port ${port} within ${waitMs} ms`);
  }

  const socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = () =>
      reject(new Error("CDP WebSocket connection refused"));
  });

  let nextId = 0;
  const waiting = new Map();
  const listeners = new Map();

  socket.onmessage = ({ data }) => {
    const msg = JSON.parse(data);
    if (msg.id) {
      const pending = waiting.get(msg.id);
      waiting.delete(msg.id);
      if (pending) {
        if (msg.error) pending.reject(new Error(msg.error.message));
        else pending.resolve(msg.result);
      }
    } else {
      for (const handler of listeners.get(msg.method) ?? []) {
        handler(msg.params);
      }
    }
  };

  const send = (method, params = {}) =>
    new Promise((resolve, reject) => {
      const id = ++nextId;
      waiting.set(id, { resolve, reject });
      socket.send(JSON.stringify({ id, method, params }));
    });

  const evaluate = async (expression, ...args) => {
    const code =
      typeof expression === "function"
        ? `(${expression})(${args.map((a) => JSON.stringify(a)).join(",")})`
        : expression;
    const { result, exceptionDetails } = await send("Runtime.evaluate", {
      expression: code,
      awaitPromise: true,
      returnByValue: true,
    });
    if (exceptionDetails) {
      throw new Error(
        exceptionDetails.exception?.description ?? exceptionDetails.text,
      );
    }
    return result.value;
  };

  return {
    send,
    evaluate,
    on: (event, handler) =>
      listeners.set(event, [...(listeners.get(event) ?? []), handler]),
    close: () => socket.close(),
    url: target.url,
  };
}

/**
 * Starts an isolated perf-lab build of ticketd-desktop and attaches via CDP.
 */
export async function startApp({
  exe,
  isolatedRoot,
  workspace,
  home = path.join(isolatedRoot, "home"),
  webview = path.join(path.dirname(workspace), "webview"),
  agent = false,
  port = DEFAULT_CDP_PORT,
  args = [],
  extraEnv = {},
  keepRun = false,
}) {
  const portBusy = await fetch(`http://127.0.0.1:${port}/json/version`).then(
    () => true,
    () => false,
  );
  if (portBusy) {
    throw new Error(
      `CDP port ${port} is already in use; stop any prior perf-lab run first.`,
    );
  }

  verifyIsolatedPath(workspace, isolatedRoot, "workspace");
  verifyIsolatedPath(home, isolatedRoot, "home");
  verifyIsolatedPath(webview, isolatedRoot, "webview");

  for (const sub of ["local", "roaming", "AppData/Local", "AppData/Roaming"]) {
    fs.mkdirSync(path.join(home, sub), { recursive: true });
  }

  // Prevent WebView2 from probing the OS password store with a blank logon.
  const localState = path.join(webview, "EBWebView", "Local State");
  if (!fs.existsSync(localState)) {
    fs.mkdirSync(path.dirname(localState), { recursive: true });
    fs.writeFileSync(
      localState,
      JSON.stringify({
        password_manager: {
          os_password_blank: false,
          os_password_last_changed: "18902592000000000",
        },
      }),
    );
  }

  const env = buildIsolatedEnv({
    root: isolatedRoot,
    workspace,
    home,
    webview,
    agent,
    extra: extraEnv,
  });

  const runDir = path.dirname(workspace);
  const launched = Date.now();
  const proc = spawn(exe, args, {
    env,
    cwd: runDir,
    stdio: ["ignore", "pipe", "pipe"],
    windowsHide: false,
  });

  let output = "";
  proc.stdout.on("data", (chunk) => (output += chunk));
  proc.stderr.on("data", (chunk) => (output += chunk));

  const page = await attachCdp(
    (t) => t.type === "page" && !/quick-capture/.test(t.url),
    { port, waitMs: 60000 },
  ).catch((error) => {
    proc.kill();
    throw new Error(`${error.message}\n${output.slice(-2000)}`);
  });

  const stop = async () => {
    try {
      page.close();
    } catch {
      // Ignore already-closed WebSocket.
    }
    if (process.platform === "win32") {
      try {
        execFileSync("taskkill", ["/PID", String(proc.pid), "/T", "/F"], {
          stdio: "ignore",
        });
      } catch {
        // Process already exited.
      }
      await sleep(700);
      for (
        let i = 0;
        i < 3 &&
        (await fetch(`http://127.0.0.1:${port}/json/version`).then(
          () => true,
          () => false,
        ));
        i += 1
      ) {
        try {
          execFileSync(
            "powershell.exe",
            [
              "-NoProfile",
              "-NonInteractive",
              "-Command",
              `Get-NetTCPConnection -State Listen -LocalPort ${port} -ErrorAction SilentlyContinue | ForEach-Object { taskkill /PID $_.OwningProcess /T /F }`,
            ],
            { stdio: "ignore" },
          );
        } catch {
          // Ignore cleanup race.
        }
        await sleep(500);
      }
    } else {
      try {
        proc.kill("SIGKILL");
      } catch {
        // Process already exited.
      }
      await sleep(500);
    }

    if (!keepRun) {
      for (let attempt = 0; attempt < 6; attempt += 1) {
        try {
          dropRunDir(runDir);
          break;
        } catch {
          await sleep(800);
        }
      }
    }
  };

  return {
    proc,
    page,
    launched,
    workspace,
    home,
    runDir,
    output: () => output,
    stop,
  };
}

function parsePosixCpuSeconds(text) {
  const match = /^(?:(\d+)-)?(?:(\d+):)?(\d+):(\d+(?:\.\d+)?)$/.exec(
    String(text ?? "").trim(),
  );
  if (!match) return NaN;
  const days = Number(match[1] ?? 0);
  const hours = Number(match[2] ?? 0);
  const minutes = Number(match[3] ?? 0);
  const seconds = Number(match[4] ?? 0);
  return days * 86400 + hours * 3600 + minutes * 60 + seconds;
}

function posixRoleOf(row, rootPid) {
  if (row.pid === rootPid) return "app";
  const cmd = row.command ?? "";
  const type = /--type=([a-z-]+)/.exec(cmd)?.[1];
  if (type) return type;
  if (/WebKitWebProcess|WebContent/i.test(cmd)) return "renderer";
  if (/WebKitGPUProcess|\bGPU\b/i.test(cmd)) return "gpu-process";
  if (/WebKitNetworkProcess|Networking/i.test(cmd)) return "network";
  return "child";
}

function readLinuxProcIo(pid) {
  if (process.platform !== "linux") return null;
  try {
    const text = fs.readFileSync(`/proc/${pid}/io`, "utf8");
    const readBytes = Number(/^read_bytes:\s+(\d+)/m.exec(text)?.[1]);
    const writeBytes = Number(/^write_bytes:\s+(\d+)/m.exec(text)?.[1]);
    const reads = Number(/^syscr:\s+(\d+)/m.exec(text)?.[1]);
    return {
      reads: Number.isFinite(reads) ? reads : NaN,
      readMB: Number.isFinite(readBytes) ? readBytes / 1e6 : NaN,
      writeMB: Number.isFinite(writeBytes) ? writeBytes / 1e6 : NaN,
    };
  } catch {
    return null;
  }
}

/**
 * Parses `ps -eo pid=,ppid=,rss=,time=,args=` output into process tree usage rows.
 */
export function parsePosixPsOutput(raw, rootPid) {
  const rows = [];
  for (const line of String(raw ?? "").split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    const match = /^(\d+)\s+(\d+)\s+(\d+)\s+(\S+)\s*(.*)$/.exec(trimmed);
    if (!match) continue;
    rows.push({
      pid: Number(match[1]),
      ppid: Number(match[2]),
      rssKiB: Number(match[3]),
      cpu: parsePosixCpuSeconds(match[4]),
      command: match[5] ?? "",
    });
  }
  const mine = new Set([rootPid]);
  let grew = true;
  while (grew) {
    grew = false;
    for (const row of rows) {
      if (mine.has(row.ppid) && !mine.has(row.pid)) {
        mine.add(row.pid);
        grew = true;
      }
    }
  }
  return rows
    .filter((row) => mine.has(row.pid))
    .map((row) => {
      const io = readLinuxProcIo(row.pid);
      const rssMB = row.rssKiB / 1024;
      return {
        pid: row.pid,
        role: posixRoleOf(row, rootPid),
        cpu: row.cpu,
        reads: io?.reads ?? NaN,
        readMB: io?.readMB ?? NaN,
        writeMB: io?.writeMB ?? NaN,
        wsMB: rssMB,
        privateMB: rssMB,
        threads: NaN,
        handles: NaN,
      };
    });
}

function samplePosixProcessUsage(app) {
  try {
    const raw = execFileSync("ps", ["-eo", "pid=,ppid=,rss=,time=,args="], {
      encoding: "utf8",
      maxBuffer: 16 * 1024 * 1024,
    });
    return {
      at: Date.now(),
      processes: parsePosixPsOutput(raw, app.proc.pid),
    };
  } catch {
    return { at: Date.now(), processes: [] };
  }
}

/**
 * Samples CPU seconds, disk read/write MB, and memory of the desktop app and its WebView tree.
 */
export function sampleProcessUsage(app) {
  if (process.platform !== "win32") {
    return samplePosixProcessUsage(app);
  }
  const script = `$all = Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe' or ProcessId=${app.proc.pid}" | Select-Object ProcessId,ParentProcessId,Name,CommandLine,UserModeTime,KernelModeTime,ReadOperationCount,ReadTransferCount,WriteTransferCount,WorkingSetSize,PrivatePageCount,ThreadCount,HandleCount; $all | ConvertTo-Json -Compress`;
  const raw = execFileSync(
    "powershell.exe",
    ["-NoProfile", "-NonInteractive", "-Command", script],
    { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 },
  ).trim();
  const rows = raw ? [].concat(JSON.parse(raw)) : [];
  const mine = new Set([app.proc.pid]);
  let grew = true;
  while (grew) {
    grew = false;
    for (const row of rows) {
      if (mine.has(row.ParentProcessId) && !mine.has(row.ProcessId)) {
        mine.add(row.ProcessId);
        grew = true;
      }
    }
  }
  const roleOf = (row) => {
    if (row.ProcessId === app.proc.pid) return "app";
    const type =
      /--type=([a-z-]+)/.exec(row.CommandLine ?? "")?.[1] ?? "browser";
    const sub =
      /--utility-sub-type=([\w.]+)/
        .exec(row.CommandLine ?? "")?.[1]
        ?.replace(/^.*\./, ":") ?? "";
    return `${type}${sub}`;
  };
  return {
    at: Date.now(),
    processes: rows
      .filter((row) => mine.has(row.ProcessId))
      .map((row) => ({
        pid: row.ProcessId,
        role: roleOf(row),
        cpu: (Number(row.UserModeTime) + Number(row.KernelModeTime)) / 1e7,
        reads: Number(row.ReadOperationCount),
        readMB: Number(row.ReadTransferCount) / 1e6,
        writeMB: Number(row.WriteTransferCount) / 1e6,
        wsMB: Number(row.WorkingSetSize) / 1e6,
        privateMB: Number(row.PrivatePageCount) / 1e6,
        threads: row.ThreadCount,
        handles: row.HandleCount,
      })),
  };
}

export function diffProcessUsage(before, after) {
  const seconds = Math.max(0.001, (after.at - before.at) / 1000);
  return after.processes.map((proc) => {
    const prev = before.processes.find((p) => p.pid === proc.pid) ?? {
      cpu: 0,
      reads: 0,
      readMB: 0,
      writeMB: 0,
    };
    return {
      role: proc.role,
      cores: +((proc.cpu - prev.cpu) / seconds).toFixed(4),
      readsPerS: +((proc.reads - prev.reads) / seconds).toFixed(1),
      readMBs: +((proc.readMB - prev.readMB) / seconds).toFixed(3),
      writeMBs: +((proc.writeMB - prev.writeMB) / seconds).toFixed(4),
      wsMB: Math.round(proc.wsMB),
      privateMB: Math.round(proc.privateMB),
      threads: proc.threads,
      handles: proc.handles,
    };
  });
}

export async function recordIpcCommands(page) {
  const open = new Map();
  const done = [];
  await page.send("Network.enable", {
    maxTotalBufferSize: 200e6,
    maxResourceBufferSize: 100e6,
  });
  page.on("Network.requestWillBeSent", (params) => {
    if (params.request.url.includes("ipc.localhost/")) {
      open.set(params.requestId, {
        name: decodeURIComponent(params.request.url.split("ipc.localhost/")[1]),
        at: params.timestamp * 1000,
      });
    }
  });
  page.on("Network.loadingFinished", (params) => {
    const entry = open.get(params.requestId);
    if (entry) {
      open.delete(params.requestId);
      done.push({
        ...entry,
        ms: params.timestamp * 1000 - entry.at,
        bytes: params.encodedDataLength,
      });
    }
  });
  page.on("Network.loadingFailed", (params) => open.delete(params.requestId));
  return {
    done,
    take: () => done.splice(0),
    waiting: () => [...open.values()].map((entry) => entry.name),
  };
}
