import {
  useEffect,
  useId,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { GitBranch, GitCommitHorizontal } from "@/features/chats/icons";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Label } from "@/components/ui/label";
import {
  formatDiffStat,
  summarizePendingDiff,
  useChatGitCommitDraft,
  useChatGitStatus,
} from "@/features/chats/chat-git";
import { useChatClient, type ChatState } from "@/features/chats/client";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import "./chat-git.css";

export interface ChatGitInspectorBarProps {
  chat: Pick<ChatState, "id" | "folder" | "activity">;
  fileSwitcher?: ReactNode;
  refreshToken?: string | number;
}

/**
 * Persistent branch telemetry strip and inline user-confirmed commit drawer
 * mounted at the top of the `Changes` inspector for Git repositories.
 */
export function ChatGitInspectorBar({
  chat,
  fileSwitcher,
  refreshToken,
}: ChatGitInspectorBarProps) {
  const client = useChatClient();
  const { status, committedSha, recordCommit } = useChatGitStatus(
    chat,
    refreshToken,
  );
  const [draft, setDraft] = useChatGitCommitDraft(chat.id);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [committing, setCommitting] = useState(false);
  const [openingPr, setOpeningPr] = useState(false);
  const [commitFailure, setCommitFailure] = useState<FailureDescription | null>(
    null,
  );
  const [prFailure, setPrFailure] = useState<FailureDescription | null>(null);
  const drawerId = useId();
  const inputId = useId();
  const barRef = useRef<HTMLDivElement | null>(null);
  const commitToggleRef = useRef<HTMLButtonElement | null>(null);
  const inputRef = useRef<HTMLTextAreaElement | null>(null);
  const canCommit = Boolean(status?.is_git_repo && status.dirty_count > 0);

  useEffect(() => {
    if (!drawerOpen || !canCommit) return;
    const inspectorRoot = barRef.current?.closest(".chat-inspector");
    if (!inspectorRoot) return;
    const onInspectorEscape = (event: Event) => {
      if (event.defaultPrevented) return;
      const activeDraft = inspectorRoot.querySelector(".diff-comment-draft");
      if (activeDraft && !activeDraft.closest("[hidden], [inert]")) return;
      event.preventDefault();
      setDrawerOpen(false);
      commitToggleRef.current?.focus({ preventScroll: true });
    };
    inspectorRoot.addEventListener(
      "ticketd:inspector-escape",
      onInspectorEscape,
    );
    return () => {
      inspectorRoot.removeEventListener(
        "ticketd:inspector-escape",
        onInspectorEscape,
      );
    };
  }, [canCommit, drawerOpen]);

  if (!status || !status.is_git_repo) {
    return (
      <>
        {/* Reserve the telemetry slot so the file switcher keeps its focus. */}
        {null}
        {fileSwitcher}
      </>
    );
  }

  const branchLabel = status.branch ?? (status.detached ? "Detached" : "Git");
  const trimmedDraft = draft.trim();
  const diffSummary = summarizePendingDiff(status);
  const fileWord = diffSummary.fileCount === 1 ? "file" : "files";
  const summaryText =
    diffSummary.added !== null && diffSummary.removed !== null
      ? `${diffSummary.fileCount} ${fileWord} · ${formatDiffStat(diffSummary.added, diffSummary.removed)}`
      : `${diffSummary.fileCount} ${fileWord} changed`;

  const toggleDrawer = () => {
    setCommitFailure(null);
    setDrawerOpen((open) => {
      const next = !open;
      if (next) {
        requestAnimationFrame(() => inputRef.current?.focus());
      }
      return next;
    });
  };

  const handleDrawerKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "Escape" || event.nativeEvent.isComposing) return;
    event.preventDefault();
    event.stopPropagation();
    event.nativeEvent.stopPropagation();
    setDrawerOpen(false);
    commitToggleRef.current?.focus({ preventScroll: true });
  };

  const handleCommit = async () => {
    if (!trimmedDraft || committing) return;
    setCommitting(true);
    setCommitFailure(null);
    try {
      const result = await client.gitCommit(chat.id, trimmedDraft);
      recordCommit(result);
      setDrawerOpen(false);
    } catch (reason) {
      setCommitFailure(
        describeFailure(reason, "commit changes", { readable: true }),
      );
    } finally {
      setCommitting(false);
    }
  };

  const handleOpenPr = async () => {
    if (openingPr) return;
    setOpeningPr(true);
    setPrFailure(null);
    try {
      await client.gitOpenPr(chat.id, status.branch ?? undefined);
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
    <>
      <div ref={barRef} className="git-inspect-bar">
        <div className="git-inspect-row">
          <div className="git-inspect-info">
            <GitBranch aria-hidden className="size-3.5 shrink-0" />
            <span className="git-inspect-branch">
              <bdo dir="ltr">{branchLabel}</bdo>
            </span>
            {status.ahead > 0 && (
              <span className="chat-git-ahead">{`↑${status.ahead}`}</span>
            )}
            {status.behind > 0 && (
              <span className="git-inspect-meta">{`↓${status.behind}`}</span>
            )}
            <span className="git-inspect-meta">
              {status.dirty_count > 0
                ? `${status.dirty_count} changed`
                : "clean"}
            </span>
            {committedSha && (
              <span className="git-inspect-committed">{`Committed ${committedSha}`}</span>
            )}
          </div>
          <div className="git-inspect-actions">
            {canCommit && (
              <Button
                ref={commitToggleRef}
                type="button"
                variant={drawerOpen ? "secondary" : "outline"}
                size="compact-caption"
                aria-expanded={drawerOpen}
                aria-controls={drawerOpen ? drawerId : undefined}
                onClick={toggleDrawer}
              >
                <GitCommitHorizontal aria-hidden />
                Commit…
              </Button>
            )}
            {status.pr_url && status.ahead > 0 && (
              <Button
                type="button"
                variant="outline"
                size="compact"
                disabled={openingPr}
                onClick={() => void handleOpenPr()}
              >
                Open PR ↗
              </Button>
            )}
          </div>
        </div>

        {prFailure && <FailureAlert size="compact" failure={prFailure} />}
      </div>

      {fileSwitcher}

      {drawerOpen && canCommit && (
        <div
          id={drawerId}
          className="git-commit-drawer"
          role="region"
          aria-label="Commit changes"
          onKeyDown={handleDrawerKeyDown}
        >
          <Label htmlFor={inputId} className="sr-only">
            Commit message
          </Label>
          <textarea
            id={inputId}
            ref={inputRef}
            className="git-commit-input"
            rows={3}
            value={draft}
            placeholder="Describe these changes…"
            disabled={committing}
            onChange={(event) => {
              setDraft(event.target.value);
              if (commitFailure) setCommitFailure(null);
            }}
          />
          {commitFailure && (
            <FailureAlert size="compact" failure={commitFailure} />
          )}
          <div className="git-commit-foot">
            <span className="git-commit-summary">{summaryText}</span>
            <div className="git-commit-actions">
              <Button
                type="button"
                variant="ghost"
                size="compact"
                disabled={committing}
                onClick={() => {
                  setDrawerOpen(false);
                  commitToggleRef.current?.focus({ preventScroll: true });
                }}
              >
                Cancel
              </Button>
              <Button
                type="button"
                variant="default"
                size="compact"
                disabled={!trimmedDraft || committing}
                onClick={() => void handleCommit()}
              >
                {committing ? "Committing…" : "Commit"}
              </Button>
            </div>
          </div>
        </div>
      )}
    </>
  );
}
