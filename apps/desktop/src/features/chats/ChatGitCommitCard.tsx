import { useMemo, useState } from "react";
import { Check, Copy, GitCommitHorizontal, GitPullRequest } from "lucide-react";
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
import "./chat-git.css";

export type DiffTarget = {
  path: string;
  title: string;
  toolId?: string;
};

export interface ChatGitCommitCardProps {
  chatId: string;
  commit: TurnGitCommit;
  status?: ChatGitStatus | null;
  onOpenDiff?: (target: DiffTarget) => void;
  fallbackDiffTarget?: DiffTarget | null;
}

export interface ChatGitCommitCardsProps {
  chat: Pick<ChatState, "id" | "folder" | "activity">;
  turn: Turn;
  onOpenDiff?: (target: DiffTarget) => void;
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
  fallbackDiffTarget = null,
}: ChatGitCommitCardProps) {
  const client = useChatClient();
  const { copied, copy } = useCopy();
  const copiedSha = copied === "Commit SHA";
  const [openingPr, setOpeningPr] = useState(false);
  const [prFailure, setPrFailure] = useState<FailureDescription | null>(null);

  const commitBranch = commit.branch ?? (commit.detached ? "Detached" : null);
  const checkoutBranch =
    status?.branch ?? (status?.detached ? "Detached" : "Git");
  const diffTarget = commit.diffTarget ?? fallbackDiffTarget;
  const canOpenPr = status ? status.is_git_repo : Boolean(commitBranch);
  const showDiffStats =
    commit.filesChanged !== null || commit.added > 0 || commit.removed > 0;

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
      <div className="git-commit-card-head">
        <div className="git-commit-card-lead">
          <GitCommitHorizontal size={14} aria-hidden />
          <span className="git-sha-pill">{commit.shortSha}</span>
          {commitBranch && (
            <span className="git-commit-branch">
              <bdo dir="ltr">{commitBranch}</bdo>
            </span>
          )}
        </div>
        <div className="git-commit-card-actions">
          {diffTarget && onOpenDiff && (
            <Button
              type="button"
              variant="ghost"
              size="compact-caption"
              onClick={() => onOpenDiff(diffTarget)}
            >
              View diff
            </Button>
          )}
          <Button
            type="button"
            variant="ghost"
            size="compact-caption"
            onClick={() => void copy("Commit SHA", commit.sha)}
          >
            {copiedSha ? <Check aria-hidden /> : <Copy aria-hidden />}
            <span>{copiedSha ? "Copied" : "Copy SHA"}</span>
          </Button>
          {canOpenPr && (
            <Button
              type="button"
              variant="ghost"
              size="compact-caption"
              disabled={openingPr}
              onClick={() => void handleOpenPr()}
            >
              <GitPullRequest aria-hidden />
              <span>Open PR ↗</span>
            </Button>
          )}
        </div>
      </div>

      <div className="git-commit-card-body">
        <p className="git-commit-title">{commit.title}</p>
        {commit.body && <p className="git-commit-body">{commit.body}</p>}
        {status?.is_git_repo && (
          <div className="git-commit-checkout text-(length:--text-caption) text-muted-foreground">
            <span>Checkout</span>{" "}
            <bdo className="git-commit-branch" dir="ltr">
              {checkoutBranch}
            </bdo>
            {" · "}
            {status.dirty_count > 0 ? `${status.dirty_count} changed` : "clean"}
            {status.ahead > 0 && (
              <>
                {" "}
                <span className="chat-git-ahead">{`↑${status.ahead}`}</span>
              </>
            )}
          </div>
        )}
        <div className="git-commit-card-meta">
          {showDiffStats && (
            <span className="git-commit-meta">
              {commit.filesChanged !== null
                ? `${commit.filesChanged} ${commit.filesChanged === 1 ? "file" : "files"} (`
                : "("}
              <span className="git-diff-add">{`+${commit.added}`}</span>{" "}
              <span className="git-diff-del">{`\u2212${commit.removed}`}</span>
              {")"}
            </span>
          )}
          {showDiffStats && <span aria-hidden>·</span>}
          {commit.check ? (
            <span className="git-commit-check">
              <StatusDot tone={checkStatusTone(commit.check.status)} size={6} />
              <span>{commit.check.label}</span>
            </span>
          ) : (
            <span>No checks reported</span>
          )}
        </div>
      </div>
      {prFailure && <FailureAlert size="compact" failure={prFailure} />}
    </article>
  );
}

function ChatGitCommitCardsInner({
  chat,
  commits,
  fallbackDiffTarget,
  onOpenDiff,
}: {
  chat: Pick<ChatState, "id" | "folder" | "activity">;
  commits: readonly TurnGitCommit[];
  fallbackDiffTarget: DiffTarget | null;
  onOpenDiff?: (target: DiffTarget) => void;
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
    />
  );
}
