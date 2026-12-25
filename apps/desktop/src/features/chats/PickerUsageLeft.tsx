import { Button } from "@/components/ui/button";
import {
  formatUsageResetTime,
  tightestUsage,
  visibleUsageWindows,
  type UsageReading,
} from "@/features/sync-status/agent-usage";

/**
 * The model picker's last line when less than a fifth of the plan is left: the
 * open picker covers the usage line under the message box, so it says so too.
 */
export function PickerUsageLeft({
  reading,
  now,
  model,
  onView,
}: {
  reading: UsageReading | undefined;
  now: number;
  model: string | null | undefined;
  onView: (button: HTMLButtonElement) => void;
}) {
  const window = tightestUsage(
    visibleUsageWindows(reading, now).filter(
      ({ scope }) =>
        scope === "account" || (model != null && scope?.model === model),
    ),
  );
  if (!window || window.used_percent <= 80) return null;
  const reset =
    window.resets_at === null
      ? null
      : formatUsageResetTime(window.resets_at * 1000, now);
  return (
    <div className="chat-picker-left">
      <span>
        <strong>
          {Math.max(0, Math.round(100 - window.used_percent))}% left
        </strong>
        {reset && ` until ${reset.localTime}`}
      </span>
      <Button
        type="button"
        variant="ghost"
        size="xs"
        className="h-7"
        onClick={(event) => onView(event.currentTarget)}
      >
        View usage
      </Button>
    </div>
  );
}
