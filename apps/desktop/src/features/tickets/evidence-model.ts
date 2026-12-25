import { createElement, type AriaAttributes } from "react";
import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";
import { toFailure } from "@/lib/api/bridge-failure";
import {
  describeFailure,
  sentence,
  type FailureDescription,
} from "@/lib/api/describe-failure";

/** The desktop set's drawing for each type, at 16px unless a row asks for 14. */
function drawn(name: DesktopIconName) {
  return ({
    className,
    size = 16,
  }: {
    className?: string;
    size?: 14 | 16;
    "aria-hidden"?: AriaAttributes["aria-hidden"];
  }) =>
    createElement(DesktopIcon, { name, size, ...(className && { className }) });
}

export const evidenceIcons = {
  pull_request: drawn("GitPullRequest"),
  commit: drawn("GitCommitHorizontal"),
  branch: drawn("GitBranch"),
  worktree: drawn("FolderGit2"),
  verification: drawn("CheckCheck"),
};

/** One name per type, in the rows and in the dialog (DB-26). */
export const typeNames = {
  pull_request: "Pull request",
  commit: "Commit",
  branch: "Branch",
  worktree: "Worktree",
  verification: "Verification",
} as const;
/** What the value field asks for, by type. */
export const valueLabels = {
  pull_request: "Pull request URL",
  commit: "URL, reference, or path",
  branch: "URL, reference, or path",
  worktree: "URL, reference, or path",
  verification: "What was checked and its outcome",
} as const;

/** A rejected save: the core's validation sentence without its prefix. */
export function saveFailure(
  reason: unknown,
  editing: boolean,
): FailureDescription {
  const failure = describeFailure(
    reason,
    editing ? "save the evidence" : "add the evidence",
  );
  const { message } = toFailure(reason);
  return message.startsWith("invalid evidence: ")
    ? {
        ...failure,
        sentence: sentence(message.slice("invalid evidence: ".length)),
        action: null,
      }
    : failure;
}

/** A commit is read by its first characters; the full value stays in the tooltip and in Copy. */
export function shortCommit(value: string): string {
  return /^[0-9a-f]{12,}$/i.test(value) ? value.slice(0, 10) : value;
}

export function isGithubLink(value: string) {
  try {
    return new URL(value).hostname === "github.com";
  } catch {
    return false;
  }
}

export const ARTIFACT_PREVIEW_CAP = 4;
export const PR_FAILING_CHECK_CAP = 3;

export function pullRequestWatchKey(key: {
  repository: string;
  number: number;
}) {
  return `${key.repository}#${key.number}`;
}

export interface PullRequestPartition<
  T extends { key: { repository: string; number: number } },
> {
  primary: T[];
  folded: T[];
  foldLabel: string;
  hideLabel: string;
  allMerged: boolean;
}

/**
 * Keeps open/draft/unobserved PRs primary inside the 4C tray and folds multiple
 * older merged/closed PRs behind a single tray disclosure. When there are no
 * open PRs, the newest terminal PR stays primary so the tray never starts empty.
 */
export function partitionPullRequests<
  T extends { key: { repository: string; number: number } },
>(
  links: readonly T[],
  watches: ReadonlyMap<
    string,
    { observation?: { state: "open" | "draft" | "merged" | "closed" } | null }
  >,
): PullRequestPartition<T> {
  const isTerminal = (link: T) => {
    const state = watches.get(pullRequestWatchKey(link.key))?.observation
      ?.state;
    return state === "merged" || state === "closed";
  };
  const active: T[] = [];
  const terminal: T[] = [];
  for (const link of links) {
    if (isTerminal(link)) terminal.push(link);
    else active.push(link);
  }
  const primary = active.length > 0 ? active : terminal.slice(0, 1);
  const candidateFold = active.length > 0 ? terminal : terminal.slice(1);
  if (candidateFold.length <= 1) {
    return {
      primary: [...active, ...terminal],
      folded: [],
      foldLabel: "",
      hideLabel: "",
      allMerged: false,
    };
  }
  const refs = candidateFold.map((link) => `#${link.key.number}`).join(", ");
  const mergedCount = candidateFold.filter(
    (link) =>
      watches.get(pullRequestWatchKey(link.key))?.observation?.state ===
      "merged",
  ).length;
  const allMerged = mergedCount === candidateFold.length;
  const stateLabel = allMerged
    ? "merged"
    : mergedCount > 0
      ? "merged or closed"
      : "closed";
  return {
    primary,
    folded: candidateFold,
    foldLabel: `+${candidateFold.length} ${stateLabel} PRs (${refs})`,
    hideLabel: `Hide ${stateLabel} PRs`,
    allMerged,
  };
}

export function artifactFoldLabel(hiddenCount: number, expanded: boolean) {
  if (expanded) return "Show fewer artifacts";
  return hiddenCount === 1
    ? "Show 1 more artifact"
    : `Show ${hiddenCount} more artifacts`;
}
