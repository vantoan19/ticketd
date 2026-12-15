import { Bot, User } from "lucide-react";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useEditingHarness } from "@/features/chats/editing-harness";
import { NewUpdateDot } from "@/features/tickets/NewUpdateDot";
import { progressBrief } from "@/features/tickets/progress-brief";
import type { LatestUpdate } from "@/lib/api/progress";
import { formatDateTime, agoSentence, plural } from "@/lib/format";
import { useNow } from "@/lib/use-now";

/**
 * The newest Plan update, as one button that jumps to Activity. It is a card
 * with the New dot while the update is unread, and a quiet well once seen.
 */
export function PlanLatestCard({
  update,
  count,
  unread,
  onJump,
}: {
  update: LatestUpdate;
  count: number;
  unread: boolean;
  onJump: () => void;
}) {
  const now = useNow();
  const editingHarness = useEditingHarness();
  const author = update.editing_agent ?? "You";
  const harness = editingHarness(update.editing_agent);
  const Icon = update.editing_agent ? Bot : User;
  const text = `${progressBrief(update.brief.text)}${update.brief.truncated ? "…" : ""}`;
  return (
    <button
      type="button"
      className="plan-latest-card"
      data-unread={unread}
      aria-description={`${unread ? "New update. " : ""}Reported ${formatDateTime(update.reported_at)}`}
      onClick={onJump}
    >
      <span className="sr-only">Go to the latest Plan update</span>
      <span className="plan-latest-byline">
        <span className="plan-latest-author">
          {harness ? (
            <HarnessMark harness={harness} name={author} decorative />
          ) : (
            <Icon aria-hidden="true" />
          )}
          {author}
        </span>
        <span aria-hidden="true">·</span>
        <span>{agoSentence(update.reported_at, now)}</span>
        {unread && (
          <span className="plan-latest-new">
            <NewUpdateDot />
            New
          </span>
        )}
        <span className="plan-latest-jump">
          {count > 1 ? `All ${plural(count, "update")}` : "Activity"} ↓
        </span>
      </span>
      <span className="plan-latest-brief">{text}</span>
    </button>
  );
}
