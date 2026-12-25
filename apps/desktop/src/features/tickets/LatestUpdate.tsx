import type { MouseEventHandler, ReactNode } from "react";
import { progressBrief } from "./progress-brief";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureState } from "@/components/ui/failure-alert";
import { Skeleton } from "@/components/ui/skeleton";
import { Time } from "@/components/ui/time";
import { SpineRow } from "@/components/ui/timeline";
import type { FailureDescription } from "@/lib/api/describe-failure";
import type { LatestUpdate as Update } from "@/lib/api/progress";
import { formatDateTime, relativeDateTime } from "@/lib/format";
import { useNow } from "@/lib/use-now";
import { RailSection } from "./RailSection";
import { useOpenTicket } from "./open-ticket";

/**
 * The latest authored update of an In progress or In review ticket. In the
 * rail it is one button: "codex · 5 h ago" over a two-line excerpt, opening
 * the update in Activity. In the property strip (`line`) it is one line,
 * "codex · 5 h ago  Drafted a fix…".
 */
export function LatestUpdate({
  active,
  onOpen,
  variant = "rail",
}: {
  /** False while the page is only a saved copy: the update is not asked for yet. */
  active: boolean;
  onOpen?: ((id: string) => void) | undefined;
  variant?: "rail" | "line";
}) {
  return active ? (
    <Reported onOpen={onOpen} variant={variant} />
  ) : (
    <Preview
      update={null}
      error={null}
      loading
      retry={() => {}}
      onOpen={onOpen}
      variant={variant}
    />
  );
}

function Reported({
  onOpen,
  variant,
}: {
  onOpen: ((id: string) => void) | undefined;
  variant: "rail" | "line";
}) {
  const { value, failure, retry } = useOpenTicket("latestUpdate");
  return (
    <Preview
      update={value ?? null}
      error={value === undefined ? failure : null}
      loading={value === undefined && failure === null}
      retry={retry}
      onOpen={onOpen}
      variant={variant}
    />
  );
}

function Preview({
  update,
  error,
  loading,
  retry,
  onOpen,
  variant,
}: {
  update: Update | null;
  error: FailureDescription | null;
  loading: boolean;
  retry: () => void;
  onOpen: ((id: string) => void) | undefined;
  variant: "rail" | "line";
}) {
  const now = useNow();
  const who = update?.editing_agent ?? "You";
  const icon = update?.editing_agent ? "Bot" : "User";
  const when = update && (
    <span>
      {who} · {relativeDateTime(update.reported_at, now)}
      {update.updated_at !== update.reported_at && " · edited"}
    </span>
  );
  const text =
    update &&
    `${progressBrief(update.brief.text)}${update.brief.truncated ? "…" : ""}`;
  const exact = update
    ? `Reported ${formatDateTime(update.reported_at)}${
        update.updated_at !== update.reported_at
          ? `, edited ${formatDateTime(update.updated_at)}`
          : ""
      }`
    : undefined;
  if (variant === "line") {
    if (loading) return <Skeleton className="h-7 w-full" />;
    if (error)
      return <FailureState size="inline" failure={error} onRetry={retry} />;
    if (!update) return null;
    return (
      <button
        type="button"
        className="latest-update-line"
        aria-label={`Go to update: ${text}`}
        aria-description={exact}
        onClick={() => onOpen?.(update.activity_id)}
      >
        <DesktopIcon name={icon} size={14} />
        {when}
        <span>{text}</span>
      </button>
    );
  }

  return (
    <RailSection label="Latest update">
      {loading ? (
        <Skeleton className="h-8" />
      ) : error ? (
        <FailureState size="inline" failure={error} onRetry={retry} />
      ) : update ? (
        <button
          type="button"
          className="latest-update"
          aria-label={`Go to update: ${text}`}
          aria-description={exact}
          onClick={() => onOpen?.(update.activity_id)}
        >
          <span className="latest-update-meta">
            <DesktopIcon name={icon} size={14} />
            {when}
          </span>
          <span className="latest-update-text">{text}</span>
        </button>
      ) : (
        <small className="rail-note">No update reported</small>
      )}
    </RailSection>
  );
}

/**
 * Quiet circular `↑` spine node in Activity linking back up to the update shown
 * in the top decision card.
 */
export function LatestUpdateSpineNode({
  update,
  author,
  details,
  actions,
  confirming = false,
  onJump,
}: {
  update: Update;
  author: string | null;
  details?: ReactNode;
  actions?: ReactNode;
  confirming?: boolean;
  onJump: MouseEventHandler<HTMLButtonElement>;
}) {
  return (
    <SpineRow
      icon="ArrowUp"
      data-latest-update=""
      data-update-id={update.activity_id}
      data-open={confirming || undefined}
      trailing={
        (details || actions) && (
          <>
            {details}
            {actions}
          </>
        )
      }
      time={<Time value={update.reported_at} format="compact" />}
    >
      <button
        type="button"
        className="ui-spine-action latest-update-pointer"
        onClick={onJump}
      >
        <span>
          {author ? (
            <>
              Latest update from <strong>{author}</strong> · shown above
            </>
          ) : (
            "Latest update · shown above"
          )}
        </span>
      </button>
    </SpineRow>
  );
}
