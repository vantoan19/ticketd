import { StatusDot, type StatusDotTone } from "@/components/ui/status-dot";
import { Button } from "@/components/ui/button";
import { Tooltip } from "@/components/ui/tooltip";
import {
  sourceLine,
  useSourceActivity,
} from "@/features/tickets/source-activity";
import { ago } from "@/features/tickets/ticket-source";
import { providerName } from "@/lib/api/sources";
import { useSources } from "@/features/settings/sources/use-sources";
import { useNow } from "@/lib/use-now";
import { usePreferences } from "@/lib/preferences";
import { useIsMobile } from "@/hooks/use-mobile";
import { sourcesNeedYou } from "@/features/settings/settings-needs";
import { SIGNED_OUT } from "@/features/settings/sources/source-rows";

/**
 * One problem on the status line: a line that opens its page, and its one
 * action. The collapsed sidebar hides the second line, so the tooltip repeats it.
 */
function NeedLine({
  id,
  tone,
  label,
  detail,
  action,
  actionName,
  folded,
  onOpen,
  onAct = onOpen,
}: {
  id: string;
  tone: StatusDotTone;
  label: string;
  detail: string;
  action: string;
  /** What the action is for, when the word alone ("Set up") would be ambiguous among the lines. */
  actionName?: string;
  folded: boolean;
  /** The line itself: opens the page that has the fix. */
  onOpen: () => void;
  /** The action; opens the same page unless it fixes the problem right here. */
  onAct?: () => void;
}) {
  return (
    <div className="sidebar-source">
      <Tooltip content={folded ? `${label} · ${detail}` : null}>
        <button
          type="button"
          className="sidebar-source-line"
          onClick={onOpen}
          aria-describedby={id}
        >
          <span className="sidebar-source-label">
            <StatusDot tone={tone} size={10} />
            {label}
          </span>
          <small id={id}>{detail}</small>
        </button>
      </Tooltip>
      <Button
        variant="ghost"
        size="sm"
        data-rail-hidden=""
        aria-label={actionName}
        onClick={onAct}
      >
        {action}
      </Button>
    </div>
  );
}

export function SourceStatusFooter() {
  const now = useNow();
  const { entries } = useSources();
  const { refreshing, sources, refreshAll, openSettings, intervalSecs } =
    useSourceActivity();
  // Only the folded rail hides the two lines, so only it repeats them.
  const { sidebarCollapsed } = usePreferences();
  const isMobile = useIsMobile();
  const folded = sidebarCollapsed && !isMobile;
  // A connection whose extension is missing has no health to show; say it here.
  const missing = sourcesNeedYou(entries, sources).filter(
    (row) =>
      row.status === "Unavailable" &&
      row.entry.saved &&
      !sources.some((status) => status.connection_id === row.entry.saved?.id),
  );
  if (sources.length === 0 && missing.length === 0) return null;
  return (
    <div className="sidebar-sources" role="group" aria-label="Ticket sources">
      {missing.map((row) => (
        <NeedLine
          key={`missing-${row.id}`}
          id={`sidebar-source-missing-${row.id}`}
          tone="attention"
          label={`${row.name} unavailable`}
          detail="Its extension is missing"
          action="Open"
          actionName={`Open ${row.name}`}
          folded={folded}
          onOpen={() => openSettings(row.entry.saved?.id)}
        />
      ))}
      {sources.map((status) => {
        const connection = status.connection_id;
        const row = connection
          ? `connection-${connection}`
          : `unassigned-${status.provider}`;
        const name =
          (connection
            ? entries.find((entry) => entry.saved?.id === connection)?.saved
                ?.name
            : undefined) ?? providerName(status.provider, entries);
        const state = sourceLine(status, refreshing);
        const synced = status.last_refreshed_at
          ? ago(status.last_refreshed_at, now)
          : null;
        const warning =
          state === "unavailable" || state === "partial" || state === "delayed";
        const count = status.unavailable_tickets;
        // The account is the problem, so the fix is signing in, not trying again.
        const signedOut =
          state === "unavailable" &&
          !!status.error &&
          SIGNED_OUT.includes(status.error.code);
        const label =
          state === "refreshing"
            ? `Refreshing ${name}…`
            : state === "synced"
              ? `${name} synced`
              : signedOut
                ? `${name} needs sign-in`
                : count > 0
                  ? `${count} source ${count === 1 ? "issue" : "issues"}`
                  : state === "unavailable"
                    ? `${name} unavailable`
                    : state === "delayed"
                      ? `${name} refresh delayed`
                      : state === "partial"
                        ? `${name} partly refreshed`
                        : `${name} not synced yet`;
        // The line under the label; the collapsed sidebar hides it, so the
        // tooltip repeats it.
        const detail =
          state === "refreshing"
            ? !status.tracked_tickets
              ? `Checking ${name} tickets`
              : `Checking ${status.tracked_tickets} ${name} ${status.tracked_tickets === 1 ? "ticket" : "tickets"}`
            : warning
              ? synced
                ? `${name} last synced ${synced}`
                : "Showing saved content"
              : `${synced ?? "Not synced yet"}${intervalSecs ? ` · every ${Math.round(intervalSecs / 60)} min` : ""}`;
        const detailId = `sidebar-source-${row}`;
        return (
          <div className="sidebar-source" key={row}>
            <Tooltip content={folded ? `${label} · ${detail}` : null}>
              <button
                type="button"
                className="sidebar-source-line"
                onClick={() => openSettings(connection)}
                aria-describedby={detailId}
              >
                <span className="sidebar-source-label">
                  {state !== "refreshing" && (
                    <StatusDot
                      tone={
                        warning
                          ? "attention"
                          : state === "synced"
                            ? "positive"
                            : "neutral"
                      }
                      size={10}
                    />
                  )}
                  {label}
                </span>
                <small id={detailId}>{detail}</small>
              </button>
            </Tooltip>
            {warning && (
              <Button
                variant="ghost"
                size="sm"
                // The rail shows only the dot: "Sign in" opens the line's page,
                // and the line's tooltip names what Retry would retry.
                data-rail-hidden=""
                onClick={() =>
                  signedOut ? openSettings(connection) : void refreshAll()
                }
              >
                {signedOut ? "Sign in" : "Retry"}
              </Button>
            )}
          </div>
        );
      })}
    </div>
  );
}
