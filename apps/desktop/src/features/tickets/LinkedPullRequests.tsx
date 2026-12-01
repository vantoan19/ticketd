import { useContext, useId, type ReactNode } from "react";
import {
  ArrowUpRight,
  GitMerge,
  GitPullRequest,
  GitPullRequestClosed,
  GitPullRequestDraft,
  RefreshCw,
} from "lucide-react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { SectionHeader } from "@/components/ui/section-header";
import { Skeleton } from "@/components/ui/skeleton";
import { Time } from "@/components/ui/time";
import { Tooltip } from "@/components/ui/tooltip";
import type { LinkedPullRequest } from "@/lib/api/client";
import type { GithubPullRequestWatch } from "@/lib/api/github-pull-requests";
import { formatDateTime } from "@/lib/format";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { PullRequestChecks, PullRequestReview } from "./PullRequestOutcomes";
import { RecordOriginLine } from "./RecordOriginLine";
import { evidenceOriginParts } from "./record-origin";
import {
  pullRequestId,
  useLinkedPullRequests,
} from "./use-linked-pull-requests";

const githubHost = "github.com";

const states = {
  open: { label: "Open", icon: GitPullRequest },
  draft: { label: "Draft", icon: GitPullRequestDraft },
  merged: { label: "Merged", icon: GitMerge },
  closed: { label: "Closed", icon: GitPullRequestClosed },
} as const;

export function LinkedPullRequests({
  reference,
  projectId,
  links,
  openLink,
  actions,
}: {
  reference: string;
  projectId: string | null;
  links: readonly LinkedPullRequest[];
  openLink: (url: string) => void;
  actions: (link: LinkedPullRequest, identity: string) => ReactNode;
}) {
  const heading = useId();
  const { watches, now, checking, failed, refresh } = useLinkedPullRequests(
    reference,
    projectId,
    links,
  );
  const navigateSettings = useContext(SettingsNavigation);
  if (links.length === 0) return null;
  function isTerminal(link: LinkedPullRequest) {
    const state = watches.get(pullRequestId(link.key))?.observation?.state;
    return state === "merged" || state === "closed";
  }

  return (
    <section className="linked-pull-requests" aria-labelledby={heading}>
      <SectionHeader
        title="Pull requests"
        titleId={heading}
        count={links.length}
        actions={
          <Button
            type="button"
            variant="ghost"
            size="compact"
            className="min-w-27"
            aria-label="Refresh pull requests"
            busy={checking}
            onClick={refresh}
          >
            <RefreshCw data-icon="inline-start" />{" "}
            {checking ? "Checking…" : "Refresh"}
          </Button>
        }
      />
      {failed && (
        <Alert tone="neutral" size="compact" role="status">
          <AlertDescription>
            Couldn’t check pull requests. Try Refresh again.
          </AlertDescription>
        </Alert>
      )}
      <ul className="pull-request-list">
        {[...links]
          .sort((a, b) => Number(isTerminal(a)) - Number(isTerminal(b)))
          .map((link) => {
            const rowId = pullRequestId(link.key);
            const item = link.evidence[0];
            if (!item) return null;
            const linkedUrl = new URL(item.value);
            linkedUrl.protocol = "https:";
            const identity = `${link.key.repository} #${link.key.number}`;
            const watch = watches.get(rowId);
            const observation = watch?.observation;
            const title = observation?.title || item.name;
            const state = observation ? states[observation.state] : null;
            const Icon = state?.icon ?? GitPullRequest;
            const problem = watch?.problem;
            const deadline = watch?.fresh_until;
            const stale = Boolean(
              observation &&
              (problem || (deadline && Date.parse(deadline) <= now)),
            );
            const loading = checking && !observation && !problem;
            const open =
              observation?.state === "open" || observation?.state === "draft";
            const githubUrl = `https://${githubHost}/${link.key.repository}/pull/${link.key.number}`;
            return (
              <li key={rowId} className="pull-request-row" aria-busy={loading}>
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
                  <span className="evidence-kind-icon text-muted-foreground">
                    <Icon aria-hidden="true" />
                  </span>
                  <Tooltip content={title} overflowOnly>
                    <Button
                      data-pull-request-title
                      type="button"
                      variant="ghost-foreground"
                      size="inline"
                      className="min-h-7 w-fit min-w-0 max-w-full justify-start"
                      aria-label={`Open ${title} on GitHub`}
                      onClick={() => openLink(linkedUrl.href)}
                    >
                      <span className="truncate">{title}</span>
                      <ArrowUpRight data-icon="inline-end" />
                    </Button>
                  </Tooltip>
                  <Tooltip content={identity} overflowOnly>
                    <span className="pull-request-identity font-mono text-xs text-muted-foreground">
                      {identity}
                    </span>
                  </Tooltip>
                  <span className="pull-request-actions evidence-reveal">
                    {actions(link, identity)}
                  </span>
                </div>
                <div className="pull-request-meta text-xs text-muted-foreground">
                  {loading ? (
                    <>
                      <span role="status">Checking GitHub…</span>
                      <Skeleton className="h-3 w-16" aria-hidden="true" />
                    </>
                  ) : observation && state ? (
                    <>
                      <span className="pull-request-state">
                        {state.label}
                        {observation.ended_at && (
                          <Time value={observation.ended_at} />
                        )}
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
                      <span className="pull-request-time">
                        {stale ? "Last checked" : "Checked"}{" "}
                        <Time value={observation.last_checked_at} />
                      </span>
                    </>
                  ) : (
                    <span>Status unavailable</span>
                  )}
                  <RecordOriginLine parts={evidenceOriginParts(item)} />
                </div>
              </li>
            );
          })}
      </ul>
    </section>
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
          Open on GitHub <ArrowUpRight data-icon="inline-end" />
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
            <ArrowUpRight data-icon="inline-end" />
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
