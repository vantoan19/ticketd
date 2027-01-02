import {
  useCallback,
  useContext,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Skeleton } from "@/components/ui/skeleton";
import { StatusDot } from "@/components/ui/status-dot";
import { Time } from "@/components/ui/time";
import { Tooltip } from "@/components/ui/tooltip";
import type { LinkedPullRequest } from "@/lib/api/client";
import type { GithubPullRequestWatch } from "@/lib/api/github-pull-requests";
import { formatDateTime } from "@/lib/format";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { useWaitingDelay } from "@/lib/waiting";
import { partitionPullRequests } from "./evidence-model";
import { PullRequestChecks, PullRequestReview } from "./PullRequestOutcomes";
import { RecordOriginLine } from "./RecordOriginLine";
import { evidenceOriginParts } from "./record-origin";
import {
  pullRequestId,
  type useLinkedPullRequests,
} from "./use-linked-pull-requests";

const githubHost = "github.com";

function pullRequestTitleButton(anchor: HTMLElement) {
  return anchor.closest("button");
}

const states = {
  open: { label: "Open", icon: "GitPullRequest" },
  draft: { label: "Draft", icon: "GitPullRequestDraft" },
  merged: { label: "Merged", icon: "GitMerge" },
  closed: { label: "Closed", icon: "GitPullRequestClosed" },
} as const;

export function LinkedPullRequests({
  projectId,
  links,
  state: { watches, now, checking, failed },
  openLink,
  openChanges,
  actions,
  rowMenu,
  rowIndicators,
  rowMenuDisabled = false,
  versions,
}: {
  projectId: string | null;
  links: readonly LinkedPullRequest[];
  state: ReturnType<typeof useLinkedPullRequests>;
  openLink: (url: string) => void;
  openChanges?: ((link: LinkedPullRequest, title: string) => void) | undefined;
  actions: (link: LinkedPullRequest, identity: string) => ReactNode;
  rowMenu?: (link: LinkedPullRequest, identity: string) => ReactNode;
  rowIndicators?: (link: LinkedPullRequest) => boolean;
  rowMenuDisabled?: boolean;
  versions: (link: LinkedPullRequest) => ReactNode;
}) {
  const listId = useId();
  const [showFolded, setShowFolded] = useState(false);
  const navigateSettings = useContext(SettingsNavigation);
  const foldButton = useRef<HTMLButtonElement>(null);
  const removedFocusedRow = useRef<string | null>(null);
  const trackRowFocus = useCallback((row: HTMLLIElement | null) => {
    if (!row) return;
    return () => {
      const document = row.ownerDocument;
      if (document.hasFocus() && row.contains(document.activeElement)) {
        removedFocusedRow.current = row.dataset.pullRequestId ?? null;
      }
    };
  }, []);
  const { primary, folded, foldLabel, hideLabel, allMerged } =
    partitionPullRequests(links, watches);
  useLayoutEffect(() => {
    const removed = removedFocusedRow.current;
    removedFocusedRow.current = null;
    const button = foldButton.current;
    // Observations can move a focused row into the closed disclosure.
    if (
      removed &&
      button &&
      !button.closest("[hidden], [inert]") &&
      button.ownerDocument.activeElement === button.ownerDocument.body &&
      folded.some((link) => pullRequestId(link.key) === removed)
    ) {
      button.focus();
    }
  }, [folded]);
  if (links.length === 0) return null;

  const shown = showFolded ? [...primary, ...folded] : primary;

  function renderPullRequestRow(link: LinkedPullRequest) {
    const rowId = pullRequestId(link.key);
    const item = link.evidence[0];
    if (!item) return null;
    const linkedUrl = new URL(item.value);
    linkedUrl.protocol = "https:";
    const identity = `${link.key.repository} #${link.key.number}`;
    const watch = watches.get(rowId);
    const observation = watch?.observation;
    const title = observation?.title || item.name;
    const prState = observation ? states[observation.state] : null;
    const icon = prState?.icon ?? "GitPullRequest";
    const problem = watch?.problem;
    const deadline = watch?.fresh_until;
    const stale = Boolean(
      observation && (problem || (deadline && Date.parse(deadline) <= now)),
    );
    const loading = checking && !observation && !problem;
    const open =
      observation?.state === "open" || observation?.state === "draft";
    const githubUrl = `https://${githubHost}/${link.key.repository}/pull/${link.key.number}`;
    const stateKey = observation?.state ?? "unknown";
    const rowNode = (
      <li
        key={rowMenu ? undefined : rowId}
        ref={trackRowFocus}
        data-pull-request-id={rowId}
        className="pull-request-row"
        aria-busy={loading}
      >
        {problem && (
          <PullRequestNotice
            problem={problem}
            login={watch.login}
            hasObservation={Boolean(observation)}
            onOpenGithub={() => openLink(linkedUrl.href)}
            onOpenSettings={
              navigateSettings
                ? (changeLogin) => {
                    navigateSettings("source-control", {
                      githubHost,
                      ...(changeLogin && projectId && { projectId }),
                    });
                  }
                : null
            }
          />
        )}
        <div className="pull-request-heading">
          <span
            className="evidence-kind-icon pull-request-kind-icon"
            data-pr-state={stateKey}
            data-stale={stale ? "" : undefined}
          >
            <DesktopIcon name={icon} size="inherit" />
          </span>
          <Button
            data-pull-request-title
            type="button"
            variant="ghost-foreground"
            size="inline"
            className="w-fit min-w-0 max-w-full justify-start"
            aria-label={
              openChanges
                ? `View changes for ${title}`
                : `Open ${title} on GitHub`
            }
            onClick={() =>
              openChanges ? openChanges(link, title) : openLink(linkedUrl.href)
            }
          >
            <Tooltip
              content={title}
              overflowOnly
              focusTarget={pullRequestTitleButton}
            >
              <span className="truncate">{title}</span>
            </Tooltip>
            <DesktopIcon
              name={openChanges ? "FileDiff" : "ArrowUpRight"}
              size={12}
              data-icon="inline-end"
            />
          </Button>
          <Tooltip content={identity} overflowOnly>
            <span className="pull-request-identity text-muted-foreground evidence-hide-on-hover">
              {identity}
            </span>
          </Tooltip>
          <span className="pull-request-actions evidence-reveal">
            {actions(link, identity)}
          </span>
        </div>
        <div className="pull-request-meta text-xs text-muted-foreground">
          {loading ? (
            <PullRequestCheckingMeta when={loading} />
          ) : observation && prState ? (
            <>
              <span className="pull-request-state" data-pr-state={stateKey}>
                {observation.state === "merged" ? (
                  <span
                    className="pull-request-merged-dot"
                    aria-hidden="true"
                  />
                ) : (
                  <StatusDot
                    tone={observation.state === "open" ? "positive" : "neutral"}
                    size={6}
                  />
                )}
                <span>{prState.label}</span>
                {observation.ended_at && <Time value={observation.ended_at} />}
              </span>
              {open && (
                <>
                  <PullRequestReview
                    review={observation.review ?? null}
                    stale={stale}
                    openLink={openLink}
                  />
                  <PullRequestChecks
                    checks={observation.checks ?? null}
                    stale={stale}
                    githubUrl={`${githubUrl}/checks`}
                    openLink={openLink}
                  />
                </>
              )}
              {stale && <span>Stale</span>}
              <span
                className="pull-request-time"
                data-stale={stale ? "" : undefined}
              >
                {stale ? "Last checked" : "Checked"}{" "}
                <Time value={observation.last_checked_at} />
              </span>
            </>
          ) : (
            <span>Status unavailable</span>
          )}
          <RecordOriginLine parts={evidenceOriginParts(item)} />
        </div>
        {versions(link)}
      </li>
    );
    return rowMenu ? (
      <ContextMenuTarget
        key={rowId}
        label={`${identity} actions`}
        disabled={rowMenuDisabled}
        indicators={rowIndicators?.(link) ?? false}
        menu={() => rowMenu(link, identity)}
      >
        {rowNode}
      </ContextMenuTarget>
    ) : (
      rowNode
    );
  }

  return (
    <div className="linked-pull-requests">
      {failed && (
        <Alert tone="neutral" size="compact" role="status">
          <AlertDescription>
            Couldn’t check pull requests. Try Refresh again.
          </AlertDescription>
        </Alert>
      )}
      <ul id={listId} className="pull-request-list" aria-label="Pull requests">
        {shown.map(renderPullRequestRow)}
      </ul>
      {folded.length > 1 && (
        <button
          ref={foldButton}
          type="button"
          className="evidence-tray-fold"
          aria-expanded={showFolded}
          aria-controls={listId}
          onClick={() => setShowFolded((open) => !open)}
        >
          <span className="evidence-tray-fold-label">
            {showFolded ? (
              <DesktopIcon name="ChevronUp" />
            ) : (
              <DesktopIcon name="ChevronDown" />
            )}
            <span>{showFolded ? hideLabel : foldLabel}</span>
          </span>
          {allMerged ? (
            <span className="pull-request-merged-dot" aria-hidden="true" />
          ) : (
            <StatusDot tone="neutral" size={6} />
          )}
        </button>
      )}
    </div>
  );
}

type Recovery = "github" | "settings" | "change_login" | null;

function PullRequestNotice({
  problem,
  login,
  hasObservation,
  onOpenGithub,
  onOpenSettings,
}: {
  problem: NonNullable<GithubPullRequestWatch["problem"]>;
  login: string | null;
  hasObservation: boolean;
  onOpenGithub: () => void;
  onOpenSettings: ((changeLogin: boolean) => void) | null;
}) {
  const { text, recovery } = recoveryFor(problem, login, hasObservation);
  return (
    <Alert tone="neutral" size="compact" role="status" className="mb-1">
      <AlertDescription>
        <span>{text}</span>
        {problem.kind === "rate_limited" && problem.retry_at && (
          <span>
            {" "}
            Retry at{" "}
            <span className="inline-block max-w-full">
              <time dateTime={problem.retry_at}>
                {formatDateTime(problem.retry_at, "medium")}
              </time>
              .
            </span>
          </span>
        )}
      </AlertDescription>
      {recovery === "github" && (
        <Button
          type="button"
          variant="ghost"
          size="compact"
          onClick={onOpenGithub}
        >
          Open on GitHub{" "}
          <DesktopIcon name="ArrowUpRight" size={12} data-icon="inline-end" />
        </Button>
      )}
      {onOpenSettings &&
        (recovery === "settings" || recovery === "change_login") && (
          <Button
            type="button"
            variant="outline"
            size="compact"
            onClick={() => onOpenSettings(recovery === "change_login")}
          >
            {recovery === "change_login"
              ? "Change login"
              : "Open Source Control"}
            <DesktopIcon name="ArrowUpRight" size={12} data-icon="inline-end" />
          </Button>
        )}
    </Alert>
  );
}

function recoveryFor(
  problem: NonNullable<GithubPullRequestWatch["problem"]>,
  login: string | null,
  hasObservation: boolean,
): { text: string; recovery: Recovery } {
  switch (problem.kind) {
    case "github_cli_missing":
      return {
        text: "Install the GitHub CLI to read pull requests.",
        recovery: "settings",
      };
    case "github_sign_in":
      return {
        text: `Sign in to ${githubHost} with the GitHub CLI.`,
        recovery: "settings",
      };
    case "project_login_unavailable":
      return {
        text: login
          ? `This Project’s GitHub CLI login (${login}) is unavailable.`
          : "This Project’s GitHub CLI login is unavailable.",
        recovery: "change_login",
      };
    case "access_denied":
      return {
        text: login
          ? `The GitHub account ${login} can’t read this pull request.`
          : "The selected GitHub account can’t read this pull request.",
        recovery: "github",
      };
    case "github_unavailable":
      return hasObservation
        ? { text: "GitHub couldn’t be reached.", recovery: null }
        : {
            text: "The GitHub CLI or GitHub couldn’t be reached.",
            recovery: "settings",
          };
    case "login_changed":
      return {
        text: "The GitHub login changed. Refresh to check again.",
        recovery: null,
      };
    case "read_unavailable":
      return {
        text: "Couldn’t read this pull request. Try Refresh again.",
        recovery: null,
      };
    case "rate_limited":
      return { text: "GitHub has paused requests.", recovery: null };
  }
}

function PullRequestCheckingMeta({ when }: { when: boolean }) {
  const slow = useWaitingDelay(when);
  if (!slow) return null;
  return (
    <>
      <span role="status">Checking GitHub…</span>
      <Skeleton immediate className="h-3 w-16" aria-hidden="true" />
    </>
  );
}
