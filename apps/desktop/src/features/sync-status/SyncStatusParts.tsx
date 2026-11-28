import type { ReactNode } from "react";
import { LoaderCircle } from "lucide-react";
import { Progress } from "@/components/ui/progress";
import { StatusDot } from "@/components/ui/status-dot";
import type { UsageWindow } from "./agent-usage";
import type { SyncStatusTone } from "./sync-status-model";

export function SyncStatusIndicator({
  tone,
  busy,
  children,
}: {
  tone?: SyncStatusTone | undefined;
  busy?: boolean | undefined;
  children: ReactNode;
}) {
  return (
    <span className="sync-status-indicator" data-tone={tone}>
      {tone && <StatusDot tone={tone} />}
      {busy && <LoaderCircle aria-hidden="true" data-spinning="" />}
      <span>{children}</span>
    </span>
  );
}

export function SyncStatusProgress({
  label,
  percent,
  compact,
}: {
  label: string;
  percent: number;
  compact?: boolean;
}) {
  return (
    <span className="sync-status-progress" data-compact={compact || undefined}>
      <Progress
        value={percent}
        aria-label={label}
        aria-hidden={compact || undefined}
      />
      {compact && (
        <>
          <span className="sr-only">{percent}% used</span>
          <span className="sync-status-percent" aria-hidden="true">
            {percent >= 80 && <StatusDot tone="attention" />}
            {percent}%
          </span>
        </>
      )}
    </span>
  );
}

export function SyncStatusUsageWindows({
  windows,
  now,
}: {
  windows: UsageWindow[];
  now: number;
}) {
  return (
    <div className="sync-status-usage-windows">
      {windows.map((window, index) => {
        const reset =
          window.resets_at === null
            ? null
            : resetTime(
                window.resets_at * 1000,
                now,
                window.used_percent < 100,
              );
        return (
          <div
            className="sync-status-usage-window"
            key={`${window.label}-${index}`}
          >
            <div className="sync-status-usage-window-label">
              <span>
                {window.label}
                {reset && (
                  <span className="sync-status-usage-reset"> {reset}</span>
                )}
              </span>
              <span className="sync-status-percent" aria-hidden="true">
                {window.used_percent >= 80 && <StatusDot tone="attention" />}
                {window.used_percent}%
              </span>
            </div>
            <SyncStatusProgress
              label={window.label}
              percent={window.used_percent}
            />
          </div>
        );
      })}
    </div>
  );
}

function resetTime(reset: number, now: number, relative: boolean) {
  const minutes = Math.max(1, Math.ceil((reset - now) / 60_000));
  const hours = Math.floor(minutes / 60);
  if (relative && hours < 6) {
    return hours < 1
      ? `resets in ${minutes} min`
      : `resets in ${hours} h ${String(minutes % 60).padStart(2, "0")} min`;
  }
  const time = new Date(reset);
  const clock = new Intl.DateTimeFormat(undefined, {
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  }).format(time);
  return time.toDateString() === new Date(now).toDateString()
    ? `resets at ${clock}`
    : `resets ${new Intl.DateTimeFormat(undefined, { weekday: "short" }).format(time)} ${clock}`;
}
