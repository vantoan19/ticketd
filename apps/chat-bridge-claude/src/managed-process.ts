// The host tracks the bridge itself. This callback reserves separate evidence
// immediately before native spawn and observes that child's exit.
import { spawn } from "node:child_process";
import {
  closeSync,
  fsyncSync,
  openSync,
  readSync,
  renameSync,
  unlinkSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, join } from "node:path";
import type { SpawnOptions } from "@anthropic-ai/claude-agent-sdk";

const NATIVE_CLAUDE_REQUIRED =
  "Managed worktrees need a native Claude Code executable. Install Claude Code with the native installer and select the binary instead of a script or launcher.";

function checkNativeExecutable(executable: string, command: string) {
  if (command !== executable) throw new Error(NATIVE_CLAUDE_REQUIRED);
  if (process.platform === "win32" && !/\.exe$/i.test(executable))
    throw new Error(NATIVE_CLAUDE_REQUIRED);
  const file = openSync(executable, "r");
  try {
    const header = Buffer.alloc(4);
    if (readSync(file, header) !== header.length)
      throw new Error(NATIVE_CLAUDE_REQUIRED);
    const native =
      process.platform === "win32"
        ? header.toString("ascii", 0, 2) === "MZ"
        : process.platform === "darwin"
          ? [
              0xfeedface, 0xcefaedfe, 0xfeedfacf, 0xcffaedfe, 0xcafebabe,
              0xbebafeca, 0xcafebabf, 0xbfbafeca,
            ].includes(header.readUInt32BE())
          : header.readUInt32BE() === 0x7f454c46;
    if (!native) throw new Error(NATIVE_CLAUDE_REQUIRED);
  } finally {
    closeSync(file);
  }
}

function errorCode(cause: unknown): string {
  return cause instanceof Error
    ? ((cause as NodeJS.ErrnoException).code ?? "unknown error")
    : "unknown error";
}

function spawnRefused(cause: unknown): boolean {
  return ["ENOENT", "EACCES", "EAGAIN", "ENOEXEC", "ENOTDIR"].includes(
    errorCode(cause),
  );
}

function publishPid(marker: string, bytes: Buffer) {
  // Atomically replace the empty reservation. On a crash before rename, the
  // untouched reservation blocks removal. The temporary file is not evidence.
  const temporary = join(dirname(marker), `.${basename(marker)}.pid`);
  const file = openSync(temporary, "wx");
  try {
    try {
      writeFileSync(file, bytes);
      fsyncSync(file);
    } finally {
      closeSync(file);
    }
    renameSync(temporary, marker);
  } catch (cause) {
    try {
      unlinkSync(temporary);
    } catch {
      // The reservation remains in place.
    }
    throw cause;
  }
}

export function managedClaudeProcess(
  executable: string,
  markers: string[],
  diagnostic: (text: string) => void,
) {
  let attempted = false;
  const reserved: string[] = [];
  function confirmExit() {
    for (const marker of reserved) {
      try {
        unlinkSync(marker);
      } catch (cause) {
        if (errorCode(cause) !== "ENOENT")
          diagnostic(
            `could not retire Claude Code worktree usage: ${errorCode(cause)}`,
          );
      }
    }
  }

  return ({ command, args, cwd, env, signal }: SpawnOptions) => {
    if (attempted) throw new Error("Claude Code already attempted to start");
    attempted = true;
    checkNativeExecutable(executable, command);
    try {
      for (const marker of markers) {
        const reservation = openSync(marker, "wx");
        reserved.push(marker);
        closeSync(reservation);
      }
    } catch (cause) {
      confirmExit();
      throw cause;
    }
    let child;
    try {
      child = spawn(command, args, {
        cwd,
        env,
        signal,
        stdio: ["pipe", "pipe", "pipe"],
        windowsHide: true,
      });
    } catch (cause) {
      if (spawnRefused(cause)) confirmExit();
      throw cause;
    }
    child.stderr.setEncoding("utf8");
    child.stderr.on("data", diagnostic);
    child.stderr.on("error", (cause) =>
      diagnostic(`Claude Code stderr failed: ${errorCode(cause)}`),
    );
    child.once("exit", confirmExit);
    child.on("error", (cause) => {
      // Node reports an OS launch refusal without a PID. An abort or unknown
      // process error is not exit evidence, especially on other JS runtimes.
      if (child.pid === undefined && spawnRefused(cause)) confirmExit();
    });
    if (!child.pid)
      throw new Error(
        "Claude Code did not report a process ID. Check the native executable and worktree folder.",
      );
    const bytes = Buffer.alloc(4);
    bytes.writeUInt32LE(child.pid);
    try {
      for (const marker of reserved) publishPid(marker, bytes);
    } catch (cause) {
      child.kill("SIGKILL");
      // Leave the evidence until this process actually exits.
      throw new Error(
        `Could not record Claude Code worktree usage (${errorCode(cause)}). Check the workspace storage and try again.`,
        { cause },
      );
    }
    return child;
  };
}
