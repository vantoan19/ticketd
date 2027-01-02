import { useId, useMemo, useState } from "react";
import { ChevronRight, GitCommitHorizontal } from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { StatusDot, type StatusDotTone } from "@/components/ui/status-dot";
import { useCopy } from "@/components/ui/use-copy";
import {
  extractTurnGitCommits,
  useChatGitStatus,
  type TurnGitCommit,
  type TurnGitCommitCheck,
} from "@/features/chats/chat-git";
import {
  useChatClient,
  type ChatGitStatus,
  type ChatState,
} from "@/features/chats/client";
import type { Turn } from "@/features/chats/model";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useReading } from "./use-transcript-scroll";
import "./chat-git.css";

export type DiffTarget = {
  path: string;
  title: string;
  toolId?: string;
};

type CommitDisclosureChange = (key: string, open: boolean) => void;

export interface ChatGitCommitCardProps {
  chatId: string;
  commit: TurnGitCommit;
  status?: ChatGitStatus | null;
  onOpenDiff?: (target: DiffTarget) => void;
  onOpenCommit?: (commit: TurnGitCommit, opener: HTMLElement) => void;
  onDisclosureChange?: CommitDisclosureChange;
  fallbackDiffTarget?: DiffTarget | null;
}

export interface ChatGitCommitCardsProps {
  chat: Pick<ChatState, "id" | "folder" | "activity">;
  turn: Turn;
  onOpenDiff?: (target: DiffTarget) => void;
  onOpenCommit?: (commit: TurnGitCommit, opener: HTMLElement) => void;
  onDisclosureChange?: CommitDisclosureChange;
}

function checkStatusTone(status: TurnGitCommitCheck["status"]): StatusDotTone {
  if (status === "passed") return "positive";
  if (status === "failed") return "attention";
  return "monitoring";
}

/**
 * Hairline Git commit receipt card rendered on assistant turns that created a
 * commit, offering `View diff`, `Copy SHA`, and host-validated `Open PR ↗`.
 */
export function ChatGitCommitCard({
  chatId,
  commit,
  status = null,
  onOpenDiff,
  onOpenCommit,
  onDisclosureChange,
  fallbackDiffTarget = null,
}: ChatGitCommitCardProps) {
  const client = useChatClient();
  const reading = useReading();
  const detailId = useId();
  const [open, setOpen] = useState(false);
  const { copied, copy } = useCopy();
  const copiedSha = copied === "Commit SHA";
  const [openingPr, setOpeningPr] = useState(false);
  const [prFailure, setPrFailure] = useState<FailureDescription | null>(null);

  const commitBranch = commit.branch ?? (commit.detached ? "Detached" : null);
  const diffTarget = commit.diffTarget ?? fallbackDiffTarget;
  const canOpenPr = status ? status.is_git_repo : Boolean(commitBranch);
  const files =
    commit.filesChanged === null
      ? null
      : `${commit.filesChanged} ${commit.filesChanged === 1 ? "file" : "files"}`;
  const ahead =
    status?.is_git_repo && commit.branch && status.branch === commit.branch
      ? status.ahead
      : 0;

  const handleOpenPr = async () => {
    if (openingPr) return;
    setOpeningPr(true);
    setPrFailure(null);
    try {
      await client.gitOpenPr(
        chatId,
        commit.branch ?? status?.branch ?? undefined,
      );
    } catch (reason) {
      setPrFailure(
        describeFailure(reason, "open the pull request", {
          readable: true,
        }),
      );
    } finally {
      setOpeningPr(false);
    }
  };

  return (
    <article
      className="git-commit-card"
      aria-label={`Commit ${commit.shortSha}`}
    >
      <button
        type="button"
        className="git-commit-toggle"
        aria-controls={open ? detailId : undefined}
        aria-expanded={open}
        onClick={(event) => {
          reading.keep(event.currentTarget, open ? undefined : detailId);
          setOpen(!open);
          onDisclosureChange?.(commit.key, !open);
        }}
      >
        <GitCommitHorizontal size={16} aria-hidden />
        <span className="git-commit-title">
          <span>{commit.title}</span>
          <ChevronRight size={14} aria-hidden />
        </span>
        <span className="git-sha-pill">{commit.shortSha}</span>
        {(commit.added > 0 || commit.removed > 0 || files) && (
          <span className="git-commit-meta">
            {commit.added > 0 && `+${commit.added} `}
            {commit.removed > 0 && `\u2212${commit.removed}`}
            {!commit.added && !commit.removed && files}
            {(commit.added > 0 || commit.removed > 0) && files && (
              <span className="sr-only"> in {files}</span>
            )}
          </span>
        )}
        {commit.check?.status === "failed" && (
          <span className="git-commit-failed">Failed</span>
        )}
      </button>
      {open && (
        <div className="git-commit-card-body" id={detailId}>
          {commit.body && <p className="git-commit-body">{commit.body}</p>}
          <div className="git-commit-card-meta">
            {commitBranch && (
              <span className="git-commit-branch">
                <bdo dir="ltr">{commitBranch}</bdo>
              </span>
            )}
            {ahead > 0 && <span>{`↑${ahead}`}</span>}
            {files && <span>{files}</span>}
            {commit.check ? (
              <span className="git-commit-check">
                <StatusDot
                  tone={checkStatusTone(commit.check.status)}
                  size={6}
                />
                <span>{commit.check.label}</span>
              </span>
            ) : (
              <span>No checks reported</span>
            )}
          </div>
          <div className="git-commit-card-actions">
            {(onOpenCommit || (diffTarget && onOpenDiff)) && (
              <Button
                type="button"
                variant="secondary"
                size="control"
                onClick={(event) => {
                  if (onOpenCommit) onOpenCommit(commit, event.currentTarget);
                  else if (diffTarget) onOpenDiff?.(diffTarget);
                }}
              >
                View diff
              </Button>
            )}
            <Button
              type="button"
              variant="ghost"
              size="control"
              onClick={() => void copy("Commit SHA", commit.sha)}
            >
              {copiedSha ? "Copied" : "Copy SHA"}
            </Button>
            {canOpenPr && (
              <Button
                type="button"
                variant="ghost"
                size="control"
                disabled={openingPr}
                onClick={() => void handleOpenPr()}
              >
                Open PR ↗
              </Button>
            )}
          </div>
          {prFailure && <FailureAlert size="compact" failure={prFailure} />}
        </div>
      )}
    </article>
  );
}

function ChatGitCommitCardsInner({
  chat,
  commits,
  fallbackDiffTarget,
  onOpenDiff,
  onOpenCommit,
  onDisclosureChange,
}: {
  chat: Pick<ChatState, "id" | "folder" | "activity">;
  commits: readonly TurnGitCommit[];
  fallbackDiffTarget: DiffTarget | null;
  onOpenDiff?: (target: DiffTarget) => void;
  onOpenCommit?: (commit: TurnGitCommit, opener: HTMLElement) => void;
  onDisclosureChange?: CommitDisclosureChange;
}) {
  const { status } = useChatGitStatus(chat);
  return (
    <div className="git-commit-cards">
      {commits.map((commit) => (
        <ChatGitCommitCard
          key={commit.key}
          chatId={chat.id}
          commit={commit}
          status={status}
          fallbackDiffTarget={fallbackDiffTarget}
          {...(onOpenDiff !== undefined && { onOpenDiff })}
          {...(onOpenCommit !== undefined && { onOpenCommit })}
          {...(onDisclosureChange !== undefined && { onDisclosureChange })}
        />
      ))}
    </div>
  );
}

/**
 * Extracts and renders Git commit receipt cards for an assistant turn when the
 * turn ran `git commit`. Returns `null` on turns without commits so ordinary
 * turns do not trigger additional status lookups.
 */
export function ChatGitCommitCards({
  chat,
  turn,
  onOpenDiff,
  onOpenCommit,
  onDisclosureChange,
}: ChatGitCommitCardsProps) {
  const commits = useMemo(() => extractTurnGitCommits(turn), [turn]);
  if (commits.length === 0) return null;
  const firstFile = turn.files?.files[0];
  const fallbackDiffTarget: DiffTarget | null = firstFile
    ? {
        path: firstFile.open_path,
        title: firstFile.path,
        ...(turn.files?.id ? { toolId: turn.files.id } : {}),
      }
    : null;
  return (
    <ChatGitCommitCardsInner
      chat={chat}
      commits={commits}
      fallbackDiffTarget={fallbackDiffTarget}
      {...(onOpenDiff !== undefined && { onOpenDiff })}
      {...(onOpenCommit !== undefined && { onOpenCommit })}
      {...(onDisclosureChange !== undefined && { onDisclosureChange })}
    />
  );
}
