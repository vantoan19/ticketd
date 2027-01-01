import { checkCommandLabel } from "@/features/chats/chat-git";
import type {
  ChangedFile,
  Step,
  TranscriptItem,
} from "@/features/chats/client";
import type { ViewStep } from "@/features/chats/model";

const CODE_FILE =
  /\.(?:[cm]?[jt]sx?|c|cc|cpp|cs|css|go|h|html|java|kt|php|py|rb|rs|scss|sh|sql|svelte|swift|vue)$/i;
const TEST_FILE = /(?:^|[/._-])(?:tests?|specs?|__tests__)(?=[/._-])/i;
const TEST_SUFFIX = /(?:Tests?|Specs?)\.[^./]+$/;

function changedPaths(step: Step): string[] {
  if (step.kind !== "edit" && step.kind !== "create" && step.kind !== "delete")
    return [];
  if ((step.state ?? "done") !== "done" || step.exit_code) return [];
  return (step.targets ?? []).map(({ text }) =>
    text.replaceAll("\\", "/").replace(/^\.\//, ""),
  );
}

function checkLabel(step: Step) {
  return step.kind === "run" && step.command && !step.ticketd?.length
    ? checkCommandLabel(step.command.trim())
    : null;
}

function checkStatus(step: Step) {
  switch (step.state ?? "done") {
    case "failed":
      return "Failed";
    case "done":
      return step.exit_code || step.timed_out ? "Failed" : "Passed";
    case "not_finished":
      return "Not finished";
    case "unknown":
      return "Not confirmed";
    default:
      return null;
  }
}

export type Retry =
  | "passed"
  | "worked"
  | "passed after a test changed"
  | "worked after a test changed"
  | "failed";

function attemptKey(step: Step, owner: string | null | undefined) {
  if (step.ticketd?.length) return undefined;
  // A generic tool name, omitted targets or a script interpreter cannot identify an action.
  const action =
    step.command?.trim() ||
    (step.kind !== "run" &&
    step.kind !== "other" &&
    !step.omitted_files &&
    step.targets?.length
      ? step.targets
          .map(({ text, lines, scope }) =>
            JSON.stringify([text, lines ?? null, scope ?? null]),
          )
          .sort()
      : null);
  return action
    ? JSON.stringify([
        step.kind,
        step.variant ?? null,
        step.folder ?? null,
        owner ?? null,
        action,
      ])
    : undefined;
}

/** Read observed attempts in transcript order, before any display rows merge. */
export function stepRetries(items: readonly TranscriptItem[]) {
  const retries = new Map<string, Retry>();
  const later = new Map<string, { step: Step; testRevision: number }>();
  let testRevision = 0;
  for (let index = items.length - 1; index >= 0; index -= 1) {
    const item = items[index];
    if (item?.kind !== "steps") continue;
    for (let i = item.steps.length - 1; i >= 0; i -= 1) {
      const step = item.steps[i]!;
      const state = checkStatus(step);
      if (state !== "Failed" && state !== "Passed") continue;
      if (
        changedPaths(step).some(
          (path) => TEST_FILE.test(path) || TEST_SUFFIX.test(path),
        )
      )
        testRevision += 1;
      const key = attemptKey(step, item.owner);
      if (!key) continue;
      const next = later.get(key);
      if (state === "Failed" && next) {
        const began = Date.parse(step.started_at ?? "");
        const nextBegan = Date.parse(next.step.started_at ?? "");
        // Calls that are known to overlap don't prove a retry.
        if (!(began + (step.duration_ms ?? 0) > nextBegan)) {
          const passed = checkLabel(step) ? "passed" : "worked";
          retries.set(
            `${item.id}:${i}`,
            checkStatus(next.step) === "Failed"
              ? "failed"
              : next.testRevision !== testRevision
                ? `${passed} after a test changed`
                : passed,
          );
        }
      }
      later.set(key, { step, testRevision });
    }
  }
  return retries;
}

export function retryWords(steps: readonly ViewStep[]) {
  const counts = new Map<Retry, number>();
  for (const { retry } of steps) {
    if (retry && retry !== "failed")
      counts.set(retry, (counts.get(retry) ?? 0) + 1);
  }
  return [...counts].map(([retry, count]) => `${count} failed, then ${retry}`);
}

export function turnChecks(
  steps: readonly ViewStep[],
  reportedFiles: readonly ChangedFile[],
) {
  const paths = new Set<string>();
  const checks = new Map<
    string,
    {
      step: ViewStep;
      label: string;
      status: NonNullable<ReturnType<typeof checkStatus>>;
      since: string;
    }
  >();
  for (let index = steps.length - 1; index >= 0; index -= 1) {
    const step = steps[index]!;
    for (const path of changedPaths(step)) paths.add(path);
    const label = checkLabel(step);
    const status = checkStatus(step);
    if (!label || !status) continue;
    const key = JSON.stringify([
      step.command?.trim(),
      step.folder ?? null,
      step.owner ?? null,
    ]);
    if (checks.has(key)) continue;
    checks.set(key, {
      step,
      label: step.description || label,
      status,
      since: paths.size
        ? `${paths.size} ${paths.size === 1 ? "file" : "files"} changed since`
        : "",
    });
  }
  return {
    checks: [...checks.values()].reverse(),
    changedCode:
      [...paths].some((path) => CODE_FILE.test(path)) ||
      reportedFiles.some((file) => file.confirmed && CODE_FILE.test(file.path)),
  };
}
