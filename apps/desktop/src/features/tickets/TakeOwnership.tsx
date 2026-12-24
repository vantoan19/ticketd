import { useRef, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { client, type Ticket } from "@/lib/api/client";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { externalSource } from "./ticket-source";

/**
 * Take ownership of a ticket whose source is unavailable. It is always a
 * deliberate, confirmed decision: the confirmation says what stays, what changes
 * and that synchronization stops, and a failed or repeated attempt reuses one
 * request id so it can never apply twice.
 */
export function TakeOwnership({
  ticket,
  refresh,
  variant = "ghost",
}: {
  ticket: Ticket;
  refresh: () => Promise<void>;
  variant?: "paper" | "ghost";
}) {
  const [open, setOpen] = useState(false);
  const [pending, setPending] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const requestId = useRef<string | null>(null);
  const source = externalSource(ticket);
  if (!source?.unavailable) return null;
  const name = source.provider_name;
  async function confirm() {
    requestId.current ??= crypto.randomUUID();
    setPending(true);
    setFailure(null);
    try {
      await client.takeOwnership(ticket.reference, requestId.current);
      requestId.current = null;
      setOpen(false);
      await refresh();
    } catch (reason) {
      setFailure(
        describeFailure(reason, `take ownership of ${ticket.reference}`),
      );
    } finally {
      setPending(false);
    }
  }
  return (
    <>
      <Button
        type="button"
        variant={variant}
        size="sm"
        onClick={() => {
          setFailure(null);
          setOpen(true);
        }}
      >
        <DesktopIcon name="UserRoundCheck" size={14} data-icon="inline-start" />
        Take ownership…
      </Button>
      <DialogShell
        open={open}
        onOpenChange={(next) => {
          if (!pending) setOpen(next);
        }}
        size="sm"
        titleDot="attention"
        title={`Take ownership of ${ticket.reference}?`}
        description={`This ticket becomes Local. Nothing is deleted or sent to ${name}.`}
        primaryLabel={pending ? "Taking ownership…" : "Take ownership"}
        primaryIcon={<DesktopIcon name="LaptopMinimal" size="inherit" />}
        initialFocus="cancel"
        blockedReason={pending ? "Taking ownership…" : null}
        busy={pending}
        {...(failure && {
          error: <FailureAlert size="compact" failure={failure} />,
        })}
        onSubmit={() => void confirm()}
      >
        <dl className="take-ownership-effects">
          <dt>Kept</dt>
          <dd>
            The last synced title, description and status, along with
            subtickets, links, dependencies and activity.
          </dd>
          <dt>Changes</dt>
          <dd>You can edit the title, description and status in ticketd.</dd>
          <dt>Stops</dt>
          <dd>
            {name} changes stop syncing. This ticket won’t reconnect
            automatically.
          </dd>
        </dl>
        <p className="source-caption">
          <span className="source-number">{source.display}</span> stays on the
          ticket. {name} comments remain read-only.
        </p>
      </DialogShell>
    </>
  );
}
