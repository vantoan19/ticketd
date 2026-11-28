import type { ReactNode } from "react";
import { LoaderCircle } from "lucide-react";
import { Progress } from "@/components/ui/progress";
import { StatusDot } from "@/components/ui/status-dot";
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
