import {
  CheckCheck,
  FolderGit2,
  GitBranch,
  GitCommitHorizontal,
  GitPullRequest,
} from "lucide-react";
import { toFailure } from "@/lib/api/bridge-failure";
import {
  describeFailure,
  sentence,
  type FailureDescription,
} from "@/lib/api/describe-failure";

export const evidenceIcons = {
  pull_request: GitPullRequest,
  commit: GitCommitHorizontal,
  branch: GitBranch,
  worktree: FolderGit2,
  verification: CheckCheck,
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
