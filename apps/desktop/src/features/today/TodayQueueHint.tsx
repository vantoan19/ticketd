import { useState } from "react";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { planningClient } from "@/lib/api/today";

export function TodayQueueHint({
  onDismiss,
  onShow,
}: {
  onDismiss: () => void;
  onShow: () => void;
}) {
  const [failure, setFailure] = useState<FailureDescription>();
  const [busy, setBusy] = useState(false);
  async function dismiss() {
    setBusy(true);
    setFailure(undefined);
    try {
      await planningClient.migrationHint(true);
      onDismiss();
    } catch (reason) {
      setFailure(describeFailure(reason, "dismiss the ticket filters hint"));
    } finally {
      setBusy(false);
    }
  }
  return (
    <aside
      className="mb-3 flex min-h-14 flex-wrap items-center gap-3 border-y border-(--group-hairline) py-2 text-sm"
      aria-label="Ticket filters moved"
    >
      <DesktopIcon name="ListFilter" className="mx-1" />
      <span className="min-w-0 flex-1">
        Ready and In progress are now filters in All tickets.
      </span>
      <Button type="button" variant="outline" size="compact" onClick={onShow}>
        Show me
      </Button>
      <IconButton
        label="Dismiss ticket filters hint"
        disabled={busy}
        onClick={() => void dismiss()}
      >
        <DesktopIcon name="X" />
      </IconButton>
      {failure && <FailureAlert failure={failure} size="compact" />}
    </aside>
  );
}
