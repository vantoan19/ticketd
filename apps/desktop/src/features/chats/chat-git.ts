import { useCallback, useEffect, useSyncExternalStore } from "react";
import {
  useChatClient,
  type ChatClient,
  type ChatGitCommitResult,
  type ChatGitStatus,
  type ChatState,
} from "@/features/chats/client";
import type { Turn } from "@/features/chats/model";

export type TurnGitCommitCheck = {
  status: "passed" | "failed" | "running";
  label: string;
};

export type TurnGitCommit = {
  key: string;
  sha: string;
  shortSha: string;
  branch: string | null;
  detached: boolean;
  title: string;
  body: string | null;
  filesChanged: number | null;
  added: number;
  removed: number;
  check: TurnGitCommitCheck | null;
  diffTarget: { path: string; title: string; toolId?: string } | null;
};

export type GitStatusSnapshot = {
  status: ChatGitStatus | null;
  loading: boolean;
  committedSha: string | null;
};

type GitChatRecord = {
  snapshot: GitStatusSnapshot;
  draft: string;
  inflight?: Promise<void> | undefined;
  generation: number;
  commitVersion: number;
  listeners: Set<() => void>;
};

const EMPTY_GIT_SNAPSHOT: GitStatusSnapshot = {
  status: null,
  loading: false,
  committedSha: null,
};

const clientStores = new WeakMap<ChatClient, Map<string, GitChatRecord>>();

function getStoreMap(client: ChatClient): Map<string, GitChatRecord> {
  let map = clientStores.get(client);
  if (!map) {
    map = new Map();
    clientStores.set(client, map);
  }
  return map;
}

function getRecord(client: ChatClient, chatId: string): GitChatRecord {
  const map = getStoreMap(client);
  let record = map.get(chatId);
  if (!record) {
    record = {
      snapshot: EMPTY_GIT_SNAPSHOT,
      draft: "",
      generation: 0,
      commitVersion: 0,
      listeners: new Set(),
    };
    map.set(chatId, record);
  }
  return record;
}

function notifyRecord(record: GitChatRecord) {
  for (const listener of record.listeners) listener();
}

export async function refreshChatGitStatus(
  client: ChatClient,
  chatId: string,
): Promise<ChatGitStatus | null> {
  if (typeof client.gitStatus !== "function") return null;
  const record = getRecord(client, chatId);
  if (record.inflight) {
    await record.inflight;
    return record.snapshot.status;
  }
  const generation = record.generation;
  record.snapshot = { ...record.snapshot, loading: true };
  notifyRecord(record);

  const run = client.gitStatus(chatId).then(
    (status) => {
      if (record.generation !== generation) return;
      record.snapshot = {
        status,
        loading: false,
        committedSha:
          status.dirty_count > 0 ? null : record.snapshot.committedSha,
      };
      notifyRecord(record);
    },
    () => {
      if (record.generation !== generation) return;
      record.snapshot = { ...record.snapshot, loading: false };
      notifyRecord(record);
    },
  );
  const pending = run.finally(() => {
    if (record.inflight === pending) {
      record.inflight = undefined;
    }
  });
  record.inflight = pending;
  await pending;
  return record.snapshot.status;
}

export function recordChatGitCommit(
  client: ChatClient,
  chatId: string,
  result: ChatGitCommitResult,
) {
  const record = getRecord(client, chatId);
  record.generation += 1;
  record.commitVersion += 1;
  record.inflight = undefined;
  record.draft = "";
  record.snapshot = {
    status: result.status,
    loading: false,
    committedSha: result.short_sha,
  };
  notifyRecord(record);
}

export function useChatGitCommitVersion(chatId: string): number {
  const client = useChatClient();
  const subscribe = useCallback(
    (listener: () => void) => {
      if (!chatId) return () => {};
      const record = getRecord(client, chatId);
      record.listeners.add(listener);
      return () => {
        record.listeners.delete(listener);
      };
    },
    [client, chatId],
  );
  const getSnapshot = useCallback(
    () => (chatId ? getRecord(client, chatId).commitVersion : 0),
    [client, chatId],
  );
  return useSyncExternalStore(subscribe, getSnapshot);
}

export function useChatGitCommitDraft(chatId: string) {
  const client = useChatClient();
  const subscribe = useCallback(
    (listener: () => void) => {
      const record = getRecord(client, chatId);
      record.listeners.add(listener);
      return () => {
        record.listeners.delete(listener);
      };
    },
    [client, chatId],
  );
  const getSnapshot = useCallback(
    () => getRecord(client, chatId).draft,
    [client, chatId],
  );
  const draft = useSyncExternalStore(subscribe, getSnapshot);
  const setDraft = useCallback(
    (next: string) => {
      const record = getRecord(client, chatId);
      if (record.draft === next) return;
      record.draft = next;
      notifyRecord(record);
    },
    [client, chatId],
  );
  return [draft, setDraft] as const;
}

export function useChatGitStatus(
  chat: Pick<ChatState, "id" | "folder" | "activity"> | null | undefined,
  refreshToken?: string | number,
) {
  const client = useChatClient();
  const chatId = chat?.id ?? "";
  const missing = chat?.folder.missing ?? true;
  const branchKey = chat?.folder.branch
    ? `${chat.folder.branch.kind}:${chat.folder.branch.name ?? ""}`
    : "";
  const folderPath = chat?.folder.path ?? "";
  const activity = chat?.activity ?? "idle";

  const subscribe = useCallback(
    (listener: () => void) => {
      if (!chatId) return () => {};
      const record = getRecord(client, chatId);
      record.listeners.add(listener);
      return () => {
        record.listeners.delete(listener);
      };
    },
    [client, chatId],
  );
  const getSnapshot = useCallback(
    () =>
      chatId && !missing
        ? getRecord(client, chatId).snapshot
        : EMPTY_GIT_SNAPSHOT,
    [client, chatId, missing],
  );
  const snapshot = useSyncExternalStore(subscribe, getSnapshot);

  useEffect(() => {
    if (!chatId || missing) return;
    void refreshChatGitStatus(client, chatId);
  }, [client, chatId, missing, folderPath, branchKey, activity, refreshToken]);

  const refresh = useCallback(
    () =>
      chatId && !missing
        ? refreshChatGitStatus(client, chatId)
        : Promise.resolve(null),
    [client, chatId, missing],
  );
  const recordCommit = useCallback(
    (result: ChatGitCommitResult) => {
      if (chatId) recordChatGitCommit(client, chatId, result);
    },
    [client, chatId],
  );

  return {
    ...snapshot,
    refresh,
    recordCommit,
  };
}

/** Formats additions and removals with the typographic minus U+2212 (`−`). */
export function formatDiffStat(added: number, removed: number): string {
  return `+${added} \u2212${removed}`;
}

export function formatGitInspectMeta(
  status: ChatGitStatus,
  committedSha: string | null,
): string {
  const parts: string[] = [];
  if (status.ahead > 0) parts.push(`↑${status.ahead}`);
  if (status.behind > 0) parts.push(`↓${status.behind}`);
  if (status.dirty_count > 0) {
    parts.push(`${status.dirty_count} changed`);
  } else {
    parts.push("clean");
  }
  if (committedSha && status.dirty_count === 0 && parts.length === 0) {
    return "clean";
  }
  return parts.join(" · ");
}

export function summarizePendingDiff(status: ChatGitStatus): {
  fileCount: number;
  added: number | null;
  removed: number | null;
} {
  const hasCounts = status.dirty_added > 0 || status.dirty_removed > 0;
  return {
    fileCount: status.dirty_count,
    added: hasCounts ? status.dirty_added : null,
    removed: hasCounts ? status.dirty_removed : null,
  };
}

function tokenizeShellArgs(input: string): string[] {
  const tokens: string[] = [];
  let current = "";
  let quote: "'" | '"' | null = null;
  let hasToken = false;

  for (let i = 0; i < input.length; i += 1) {
    const ch = input[i];
    if (ch === undefined) break;

    if (quote === "'") {
      if (ch === "'") {
        quote = null;
      } else {
        current += ch;
      }
      hasToken = true;
      continue;
    }

    if (quote === '"') {
      if (ch === '"') {
        quote = null;
      } else if (ch === "\\" && i + 1 < input.length) {
        const next = input[i + 1];
        if (next === "n") current += "\n";
        else if (next === "t") current += "\t";
        else current += next ?? "";
        i += 1;
      } else {
        current += ch;
      }
      hasToken = true;
      continue;
    }

    if (/\s/.test(ch)) {
      if (hasToken) {
        tokens.push(current);
        current = "";
        hasToken = false;
      }
      continue;
    }

    if (ch === "'" || ch === '"') {
      quote = ch;
      hasToken = true;
      continue;
    }

    if (ch === "\\" && i + 1 < input.length) {
      current += input[i + 1] ?? "";
      i += 1;
      hasToken = true;
      continue;
    }

    current += ch;
    hasToken = true;
  }

  if (hasToken) tokens.push(current);
  return tokens;
}

const VALUE_GIT_FLAGS = new Set([
  "-C",
  "-c",
  "--git-dir",
  "--work-tree",
  "--namespace",
]);

function splitCommandSegments(command: string): string[] {
  const segments: string[] = [];
  let current = "";
  let quote: "'" | '"' | null = null;

  for (let i = 0; i < command.length; i += 1) {
    const ch = command[i];
    if (ch === undefined) break;
    if (quote) {
      current += ch;
      if (ch === "\\" && quote === '"' && i + 1 < command.length) {
        current += command[i + 1] ?? "";
        i += 1;
      } else if (ch === quote) {
        quote = null;
      }
      continue;
    }
    if (ch === "'" || ch === '"') {
      quote = ch;
      current += ch;
      continue;
    }
    if (ch === ";" || ch === "\n") {
      segments.push(current);
      current = "";
      continue;
    }
    if (
      (ch === "&" && command[i + 1] === "&") ||
      (ch === "|" && command[i + 1] === "|")
    ) {
      segments.push(current);
      current = "";
      i += 1;
      continue;
    }
    current += ch;
  }
  if (current) segments.push(current);
  return segments;
}

function parseGitCommand(segment: string) {
  const tokens = tokenizeShellArgs(segment);
  let index = 0;
  while (
    /^[A-Za-z_][A-Za-z0-9_]*=/.test(tokens[index] ?? "") ||
    tokens[index] === "sudo" ||
    tokens[index] === "env" ||
    tokens[index] === "command"
  ) {
    index += 1;
  }
  const binary = tokens[index];
  if (
    !binary ||
    (binary !== "git" && !binary.endsWith("/git") && !binary.endsWith("\\git"))
  ) {
    return null;
  }

  const args = tokens.slice(index + 1);
  for (let actionIndex = 0; actionIndex < args.length; actionIndex += 1) {
    const action = args[actionIndex];
    if (!action) continue;
    if (VALUE_GIT_FLAGS.has(action)) {
      actionIndex += 1;
      continue;
    }
    if (action.startsWith("-")) continue;
    return {
      action,
      args: args.slice(actionIndex + 1),
      direct: index === 0 && actionIndex === 0,
    };
  }
  return null;
}

function findGitCommitSegment(command: string) {
  const segments = splitCommandSegments(command);
  for (const [segmentIndex, raw] of segments.entries()) {
    const git = parseGitCommand(raw);
    if (git?.action !== "commit" || git.args.includes("--dry-run")) continue;
    // These are the only prefixes whose working tree we can tie to the Step folder.
    const inStepFolder =
      git.direct &&
      segmentIndex === segments.length - 1 &&
      segments
        .slice(0, segmentIndex)
        .every((part) => /^\s*git (?:add|diff|status)\b/.test(part));
    return { args: git.args, inStepFolder };
  }
  return null;
}

// Keep attribution through common, direct read-only queries. Even a Git
// command that leaves HEAD alone can replace the files used by the next check.
const READ_ONLY_GIT_QUERY =
  /^git\s+(?:status(?:\s+(?:-sb?|-bs|--short|--branch|--porcelain(?:=v[12])?))*|diff\s+--(?:stat|name-only)|rev-parse\s+HEAD)$/;

function extractBodyFromCommitArgs(args: string[]): string | null {
  const messages: string[] = [];
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    if (!arg) continue;
    if ((arg === "-m" || arg === "--message") && i + 1 < args.length) {
      messages.push(args[i + 1] ?? "");
      i += 1;
    } else if (arg.startsWith("--message=")) {
      messages.push(arg.slice("--message=".length));
    } else if (arg.startsWith("-m") && arg.length > 2) {
      messages.push(arg.slice(2));
    }
  }
  if (messages.length > 1) {
    const extra = messages
      .slice(1)
      .map((part) => part.trim())
      .filter(Boolean)
      .join("\n\n");
    return extra || null;
  }
  const single = messages[0];
  if (!single) return null;
  const normalized = single.replace(/\r\n/g, "\n");
  const newlineAt = normalized.indexOf("\n");
  if (newlineAt < 0) return null;
  const body = normalized.slice(newlineAt + 1).trim();
  return body || null;
}

const CHECK_NAME = /^(?:test|lint|typecheck|type-check|build)(?:[:-][\w:-]+)?$/;
const CHECK_TOOLS = new Set(["eslint", "jest", "pytest", "tsc"]);
const REPOSITORY_CHECK_MODES = new Set([
  "all",
  "fast",
  "slow",
  "clippy",
  "rust",
  "ui",
]);
const NON_CHECK_ARGUMENTS = new Set([
  "-h",
  "--help",
  "-v",
  "--version",
  "--if-present",
  "--dry-run",
  "--dry",
  "--fix",
  "--write",
  "--updateSnapshot",
  "--update-snapshots",
  "-u",
  "--clean",
  "--showConfig",
  "--show-config",
  "--print-config",
  "--init",
  "--env-info",
  "--listFilesOnly",
  "--fixtures",
  "--funcargs",
  "--fixtures-per-test",
  "--markers",
  "--listTests",
  "--list-tests",
  "--list",
  "--collect-only",
  "--co",
  "--no-run",
  "--passWithNoTests",
  "--pass-with-no-tests",
]);
const DIRECTORY_ARGUMENTS = new Set([
  "-C",
  "--cwd",
  "--dir",
  "--prefix",
  "--root",
  "--rootdir",
  "--root-dir",
  "--rootDir",
  "--manifest-path",
  "--project",
  "-p",
]);

/** Attribute direct checks whose status and working folder are known. */
export function checkCommandLabel(command: string): string | null {
  if (/[|;&\r\n`$<>]/.test(command)) return null;
  const args = tokenizeShellArgs(command);
  if (
    args.some((arg) => {
      const flag = arg.split("=", 1)[0] ?? "";
      return (
        NON_CHECK_ARGUMENTS.has(flag) ||
        (DIRECTORY_ARGUMENTS.has(flag) &&
          !(flag === "-p" && args[0] === "cargo")) ||
        /^-C.+/.test(flag)
      );
    })
  )
    return null;
  return directCheckLabel(args);
}

function directCheckLabel(args: string[]): string | null {
  const [program, action, script] = args;
  const tool = program?.replace(/^\.\/node_modules\/\.bin\//, "");
  if (!tool) return null;
  if (tool === "./scripts/check" || tool === "scripts/check") {
    if (args.includes("plan")) return null;
    const mode = args.find(
      (arg, index) => index > 0 && REPOSITORY_CHECK_MODES.has(arg),
    );
    return mode ? `check ${mode}` : "check";
  }
  if (CHECK_TOOLS.has(tool)) return tool;
  if (tool === "vitest" && action === "run") return "vitest";
  if (tool === "nextest" && action === "run") return "nextest run";
  if (tool === "cargo" && action === "nextest" && script === "run")
    return "cargo nextest run";
  if (tool === "cargo" && action === "check") return "cargo check";
  if (!["cargo", "npm", "pnpm", "yarn", "bun"].includes(tool)) return null;
  if (action === "run" && script && CHECK_NAME.test(script))
    return `${tool} run ${script}`;
  return action && CHECK_NAME.test(action) ? `${tool} ${action}` : null;
}

/** Identify a Turn's direct checks without attributing them to a Git revision. */
export function turnCheckCommandLabel(command: string): string | null {
  if (/[|;&\r\n`$<>]/.test(command)) return null;
  const args = tokenizeShellArgs(command);
  const [program, action] = args;
  const tool = program?.replace(/^\.\/node_modules\/\.bin\//, "");
  const verbose = tool === "pytest" || tool === "cargo" || tool === "go";
  const flags = args.slice(1).map((arg) => arg.split("=", 1)[0] ?? "");
  if (
    flags.some((flag) => {
      if (flag === "-v") return !verbose;
      if (
        tool === "go" &&
        ["-list", "-test.list", "-help", "-test.help"].includes(flag)
      )
        return true;
      if (tool === "cargo" && ["-V", "--list", "--no-run"].includes(flag))
        return true;
      return NON_CHECK_ARGUMENTS.has(flag);
    })
  )
    return null;
  if (tool === "cargo" && action === "clippy") return "cargo clippy";
  if (tool === "go" && action === "test") return "go test";
  return directCheckLabel(args);
}

export function commandMayHaveChangedFiles(command: string | null): boolean {
  return (
    command === null ||
    (!READ_ONLY_GIT_QUERY.test(command) && !turnCheckCommandLabel(command))
  );
}

function checkForCommit(rows: Turn["rows"], folder: string | null | undefined) {
  const checks = new Map<string, TurnGitCommitCheck>();
  for (const row of rows) {
    if (row.kind !== "step") continue;
    const { step } = row;
    if (step.state === "declined") continue;
    if (step.kind === "read" || step.kind === "search" || step.kind === "web")
      continue;
    if (step.kind !== "run") break;
    const command = (step.command ?? step.target).trim();
    if (READ_ONLY_GIT_QUERY.test(command)) continue;
    const label = checkCommandLabel(command);
    // An unrecognized action leaves us with no evidence that the next check
    // would still run against the committed files. Keep checks seen before it.
    if (!label) break;
    if ((step.folder ?? null) !== (folder ?? null)) continue;
    const { state, exit_code: exitCode } = step;
    const status =
      state === "running"
        ? "running"
        : state === "failed" || (exitCode != null && exitCode !== 0)
          ? "failed"
          : state === "done" || exitCode === 0
            ? "passed"
            : null;
    if (!status) continue;
    checks.delete(command);
    checks.set(command, {
      status,
      label: `${label} · ${step.result?.trim() || status}`,
    });
  }
  const newestFirst = [...checks.values()].reverse();
  return (
    newestFirst.find((check) => check.status === "failed") ??
    newestFirst.find((check) => check.status === "running") ??
    newestFirst[0] ??
    null
  );
}

function findTurnDiffTarget(turn: Turn) {
  const firstFile = turn.files?.files[0];
  if (firstFile) {
    return {
      path: firstFile.open_path,
      title: firstFile.path,
      ...(turn.files?.id ? { toolId: turn.files.id } : {}),
    };
  }
  for (const row of turn.rows) {
    if (
      row.kind === "step" &&
      (row.step.kind === "edit" || row.step.kind === "create")
    ) {
      const target = row.step.targets?.[0]?.text;
      if (target) {
        return {
          path: target,
          title: target,
          ...(row.step.toolId ? { toolId: row.step.toolId } : {}),
        };
      }
    }
  }
  return null;
}

const COMMIT_HEADER_RE = /^\s*\[([^\]]+?)\s+([0-9a-f]{7,40})\]\s+(.+)$/gm;
const NUMSTAT_SUMMARY_RE =
  /^\s*(\d+)\s+files?\s+changed(?:,\s+(\d+)\s+insertions?\(\+\))?(?:,\s+(\d+)\s+deletions?\(-\))?/m;

/**
 * Pure parser extracting completed `git commit` cards from a Turn's executed `run` steps.
 * Returns commits in chronological order within the Turn; never invents synthetic commits.
 */
export function extractTurnGitCommits(turn: Turn): TurnGitCommit[] {
  const commits: TurnGitCommit[] = [];
  const diffTarget = findTurnDiffTarget(turn);

  for (let rowIndex = 0; rowIndex < turn.rows.length; rowIndex += 1) {
    const row = turn.rows[rowIndex];
    if (!row || row.kind !== "step" || row.step.kind !== "run") continue;

    const step = row.step;
    const state = step.state ?? "done";
    if (state !== "done" || (step.exit_code != null && step.exit_code !== 0)) {
      continue;
    }

    const command = step.command ?? step.target;
    const commit = findGitCommitSegment(command);
    if (!commit) continue;

    const output = step.output ?? "";
    const headers = [...output.matchAll(COMMIT_HEADER_RE)];
    if (headers.length === 0) continue;

    const check = commit.inStepFolder
      ? checkForCommit(turn.rows.slice(rowIndex + 1), step.folder)
      : null;
    const body = extractBodyFromCommitArgs(commit.args);

    for (let h = 0; h < headers.length; h += 1) {
      const match = headers[h];
      if (!match) continue;
      const branchRaw = (match[1] ?? "")
        .replace(/\s+\(root-commit\)$/, "")
        .trim();
      const detached = branchRaw === "detached HEAD";
      const branch = detached ? null : branchRaw || null;
      const sha = match[2] ?? "";
      const shortSha = sha.slice(0, 7);
      const title = (match[3] ?? "").trim();
      const start = (match.index ?? 0) + match[0].length;
      const end = headers[h + 1]?.index ?? output.length;
      const slice = output.slice(start, end);
      const numMatch = NUMSTAT_SUMMARY_RE.exec(slice);

      let filesChanged: number | null = null;
      let added = 0;
      let removed = 0;
      if (numMatch) {
        filesChanged = Number(numMatch[1]);
        added = Number(numMatch[2] ?? 0);
        removed = Number(numMatch[3] ?? 0);
      }

      commits.push({
        key: `${row.key}:${sha}`,
        sha,
        shortSha,
        branch,
        detached,
        title,
        body,
        filesChanged,
        added,
        removed,
        check,
        diffTarget,
      });
    }
  }

  return commits;
}
