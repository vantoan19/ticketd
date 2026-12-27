import {
  useCallback,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { ArrowUpRight, CircleDashed, CircleX, LoaderCircle } from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Disclosure } from "@/components/ui/disclosure";
import { Spinner } from "@/components/ui/spinner";
import { StatusDot } from "@/components/ui/status-dot";
import { Time } from "@/components/ui/time";
import { Tooltip } from "@/components/ui/tooltip";
import type {
  GithubPullRequestChecks,
  GithubPullRequestReview,
} from "@/lib/api/github-pull-requests";
import { PR_FAILING_CHECK_CAP } from "./evidence-model";

const reviewLabels = {
  approved: { label: "Approved", tone: "positive" },
  changes_requested: { label: "Changes requested", tone: "attention" },
  required: { label: "Review required", tone: null },
} as const;

type OutcomeTone = "positive" | "attention" | "error" | "neutral";

function OutcomeSeparator() {
  return <span className="pull-request-outcome-sep" aria-hidden="true" />;
}

function OutcomeLabel({ children }: { children: ReactNode }) {
  return <span className="pull-request-outcome-label">{children}</span>;
}

function useOutcomeFocusFallback(
  trigger?: RefObject<HTMLButtonElement | null>,
) {
  return useCallback(
    (element: HTMLElement | null) => {
      if (!element) return;
      return () => {
        if (!element.contains(document.activeElement)) return;
        const title = element
          .closest("li")
          ?.querySelector<HTMLButtonElement>("[data-pull-request-title]");
        if (trigger?.current?.isConnected) {
          trigger.current.focus({ preventScroll: true });
        } else if (title) {
          // The lifecycle can also move the row when these controls disappear.
          queueMicrotask(() => {
            if (document.activeElement === document.body && title.isConnected) {
              title.focus({ preventScroll: true });
            }
          });
        }
      };
    },
    [trigger],
  );
}

export function PullRequestReview({
  review,
  stale,
  openLink,
}: {
  review: GithubPullRequestReview | null;
  stale: boolean;
  openLink: (url: string) => void;
}) {
  const fallback = useOutcomeFocusFallback();
  const trigger = useRef<HTMLButtonElement>(null);
  const focusTrigger = useOutcomeFocusFallback(trigger);
  if (!review) {
    return (
      <>
        <OutcomeSeparator />
        <OutcomeLabel>No review decision</OutcomeLabel>
      </>
    );
  }
  const { label, tone } = reviewLabels[review.decision];
  const outcomeTone: OutcomeTone = stale || !tone ? "neutral" : tone;
  const content = (
    <>
      {tone && <StatusDot tone={stale ? "neutral" : tone} size={6} />}
      <span>{label}</span>
    </>
  );
  if (!review.reviewer && !review.submitted_at && !review.url) {
    return (
      <>
        <OutcomeSeparator />
        <span className="pull-request-outcome" data-outcome-tone={outcomeTone}>
          <OutcomeLabel>{content}</OutcomeLabel>
        </span>
      </>
    );
  }
  const url = review.url;
  return (
    <>
      <OutcomeSeparator />
      <span className="pull-request-outcome" data-outcome-tone={outcomeTone}>
        <Disclosure
          ref={fallback}
          triggerRef={trigger}
          label={<OutcomeLabel>{content}</OutcomeLabel>}
          variant="caption"
          iconSize={12}
          closeOnEscape
        >
          <div className="pull-request-outcome-details">
            {review.reviewer && <span>{review.reviewer}</span>}
            {review.submitted_at && (
              <span ref={focusTrigger}>
                <Time value={review.submitted_at} />
              </span>
            )}
            {url && (
              <Button
                ref={focusTrigger}
                type="button"
                variant="link"
                size="inline"
                onClick={() => openLink(url)}
              >
                Open review on GitHub <ArrowUpRight data-icon="inline-end" />
              </Button>
            )}
          </div>
        </Disclosure>
      </span>
    </>
  );
}

type Check = GithubPullRequestChecks["items"][number];

const checkStates = {
  failed: { group: "failure", label: "Failed" },
  cancelled: { group: "failure", label: "Cancelled" },
  timed_out: { group: "failure", label: "Timed out" },
  action_required: { group: "failure", label: "Action required" },
  stale: { group: "failure", label: "Stale" },
  startup_failure: { group: "failure", label: "Startup failure" },
  error: { group: "failure", label: "Error" },
  running: { group: "running", label: "Running" },
  pending: { group: "pending", label: "Pending" },
  queued: { group: "pending", label: "Queued" },
  waiting: { group: "pending", label: "Waiting" },
  passed: { group: "other", label: "Passed" },
  neutral: { group: "other", label: "Neutral" },
  skipped: { group: "other", label: "Skipped" },
  unknown: { group: "other", label: "Unknown" },
} as const;

const checkRowIcons = {
  failure: CircleX,
  running: LoaderCircle,
  pending: CircleDashed,
  other: null,
};

const checkLabels = {
  pending: "Checks pending",
  running: "Checks running",
  failed: "Checks failed",
  passed: "Checks passed",
  no_checks: "No checks reported",
  unavailable: "Checks unavailable",
};

function ChecksFailed({ label, stale }: { label: string; stale: boolean }) {
  return (
    <span
      className="pull-request-check-failure"
      data-stale={stale ? "" : undefined}
    >
      <DesktopIcon name="CircleX" size="inherit" />
      {label}
    </span>
  );
}

export function PullRequestChecks({
  checks,
  stale,
  githubUrl,
  openLink,
}: {
  checks: GithubPullRequestChecks | null;
  stale: boolean;
  githubUrl: string;
  openLink: (url: string) => void;
}) {
  const trigger = useRef<HTMLButtonElement>(null);
  const fallback = useOutcomeFocusFallback();
  const focusTrigger = useOutcomeFocusFallback(trigger);
  const restoreFocus = useCallback(() => {
    trigger.current?.focus({ preventScroll: true });
  }, []);
  const [showAllFailures, setShowAllFailures] = useState(false);

  const items = checks?.items ?? [];
  const byGroup = (group: (typeof checkStates)[Check["state"]]["group"]) =>
    items.filter((item) => checkStates[item.state].group === group);
  const failures = byGroup("failure");
  const running = byGroup("running");
  const pending = byGroup("pending");
  const visibleFailures =
    showAllFailures || failures.length <= PR_FAILING_CHECK_CAP
      ? failures
      : failures.slice(0, PR_FAILING_CHECK_CAP);
  const hiddenFailures = failures.length - visibleFailures.length;
  const active = [...visibleFailures, ...running, ...pending];
  const allActiveCount = failures.length + running.length + pending.length;
  const other = ["passed", "neutral", "skipped", "unknown"]
    .map((state) => ({
      state,
      count: items.filter((item) => item.state === state).length,
    }))
    .filter(({ count }) => count > 0);

  const checkStatus = checks?.status ?? "unavailable";
  let label = checkLabels[checkStatus];
  if (checkStatus === "failed" && failures.length) {
    label = `${failures.length} ${failures.length === 1 ? "check" : "checks"} failed`;
  }
  if (checkStatus === "running" && allActiveCount < items.length) {
    label = `${label} · ${items.length - allActiveCount}/${items.length}`;
  }
  if (
    checkStatus === "passed" &&
    items.length > 1 &&
    other.length === 1 &&
    other[0]?.state === "passed"
  ) {
    label = `${items.length} checks passed`;
  }
  const outcomeTone: OutcomeTone = stale
    ? "neutral"
    : checkStatus === "failed"
      ? "error"
      : checkStatus === "passed"
        ? "positive"
        : "neutral";
  const status =
    checkStatus === "failed" ? (
      <ChecksFailed label={label} stale={stale} />
    ) : checkStatus === "passed" ? (
      <>
        <StatusDot tone={stale ? "neutral" : "positive"} size={6} />
        <span>{label}</span>
      </>
    ) : checkStatus === "pending" || checkStatus === "running" ? (
      <span className="pull-request-check-active">
        {checkStatus === "pending" ? (
          <CircleDashed aria-hidden="true" />
        ) : (
          <LoaderCircle aria-hidden="true" />
        )}
        {label}
      </span>
    ) : (
      label
    );
  const revision = checks?.revision;
  const hasFailureFold = failures.length > PR_FAILING_CHECK_CAP;
  return (
    <>
      <OutcomeSeparator />
      <span className="pull-request-outcome" data-outcome-tone={outcomeTone}>
        <Disclosure
          ref={fallback}
          label={<OutcomeLabel>{status}</OutcomeLabel>}
          variant="caption"
          iconSize={12}
          closeOnEscape
          triggerRef={trigger}
        >
          <div className="pull-request-outcome-details pull-request-check-header">
            {revision && (
              <span ref={focusTrigger} className="pull-request-check-revision">
                <span>
                  {stale ? "Last known · " : ""}
                  {revision.source === "test_merge"
                    ? "Test merge commit"
                    : "PR head"}
                </span>
                <Tooltip content={revision.sha}>
                  <code tabIndex={0}>{revision.sha.slice(0, 7)}</code>
                </Tooltip>
              </span>
            )}
            <Button
              type="button"
              variant="link"
              size="inline"
              onClick={() => openLink(githubUrl)}
            >
              View checks on GitHub <ArrowUpRight data-icon="inline-end" />
            </Button>
          </div>
          {active.length > 0 && (
            <ul
              className="pull-request-check-list"
              aria-label="Reported checks"
            >
              {active.map((check) => (
                <CheckRow
                  key={check.id}
                  check={check}
                  stale={stale}
                  url={check.url ?? githubUrl}
                  openLink={openLink}
                  restoreFocus={restoreFocus}
                />
              ))}
            </ul>
          )}
          {(other.length > 0 || hasFailureFold) && (
            <div className="pull-request-outcome-details pull-request-check-summary">
              {other.length > 0 && (
                <span className="pull-request-check-other">
                  {other.map(({ state, count }) => (
                    <span key={state}>
                      {count} {state}
                    </span>
                  ))}
                </span>
              )}
              {hasFailureFold && (
                <span className="pull-request-check-fold">
                  <Button
                    type="button"
                    variant="ghost"
                    size="compact"
                    aria-expanded={showAllFailures}
                    onClick={() => setShowAllFailures((open) => !open)}
                  >
                    {showAllFailures
                      ? "Show fewer"
                      : `+${hiddenFailures} more failed`}
                  </Button>
                </span>
              )}
            </div>
          )}
        </Disclosure>
      </span>
    </>
  );
}

function CheckRow({
  check,
  stale,
  url,
  openLink,
  restoreFocus,
}: {
  check: Check;
  stale: boolean;
  url: string;
  openLink: (url: string) => void;
  restoreFocus: () => void;
}) {
  const buttonRef = useCallback(
    (button: HTMLButtonElement | null) => {
      if (!button) return;
      return () => {
        // Replacing the revision or settling a run can remove a focused check.
        if (button === document.activeElement) restoreFocus();
      };
    },
    [restoreFocus],
  );
  const { group, label } = checkStates[check.state];
  const CheckIcon = checkRowIcons[group];
  return (
    <li className="pull-request-check-row">
      <Button
        ref={buttonRef}
        type="button"
        variant="ghost-foreground"
        size="inline"
        className="w-fit min-w-0 max-w-full justify-start"
        onClick={() => openLink(url)}
      >
        {group === "running" && !stale ? (
          <span className="pull-request-check-icon inline-flex">
            <Spinner data-icon="inline-start" />
          </span>
        ) : CheckIcon ? (
          <CheckIcon
            aria-hidden="true"
            data-icon="inline-start"
            data-check-group={group}
            className="pull-request-check-icon"
            data-stale={stale ? "" : undefined}
          />
        ) : null}
        <span className="whitespace-normal wrap-anywhere text-start">
          {check.name}
        </span>
        <ArrowUpRight data-icon="inline-end" />
      </Button>
      <span
        className="pull-request-check-status"
        data-check-group={group}
        data-stale={stale ? "" : undefined}
      >
        {label}
      </span>
    </li>
  );
}
