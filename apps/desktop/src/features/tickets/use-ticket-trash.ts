import { useState, type RefObject } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import { useOwnerEndingGuard } from "@/features/tabs/owner-ending";
import { client, type Ticket } from "@/lib/api/client";
import { describeFailure } from "@/lib/api/describe-failure";

export type SetTicketTrashedOptions = {
  /** Ticket title shown as subtitle when confirming session closure. */
  title?: string | null | undefined;
  returnFocus?: RefObject<HTMLElement | null> | undefined;
  resolveReturnFocus?: (() => HTMLElement | null) | undefined;
};

/**
 * Moves a ticket to Trash or restores it. Moving a ticket to Trash checks for
 * running terminals first via `useOwnerEndingGuard()` so the person can cancel
 * or close its terminals and Browser tabs before trashing. The outcome goes to
 * the pane's status line: "Moved T-1 to Trash" with Undo, "Restored T-1", or
 * the failure with Retry. Nothing is inserted into the page.
 */
export function useTicketTrash(changed: (ticket: Ticket) => Promise<void>) {
  const [pending, setPending] = useState(false);
  const statusLine = useStatusLine();
  const ownerEnding = useOwnerEndingGuard();

  async function restore(reference: string) {
    await changed(await client.setTrashed(reference, false));
  }

  async function performSetTrashed(reference: string, value: boolean) {
    setPending(true);
    try {
      await changed(await client.setTrashed(reference, value));
      statusLine.show(
        value
          ? {
              message: `Moved ${reference} to Trash`,
              undo: () => restore(reference),
            }
          : { message: `Restored ${reference}` },
      );
    } catch (reason) {
      const failure = describeFailure(
        reason,
        value ? `move ${reference} to Trash` : `restore ${reference}`,
      );
      statusLine.show({
        tone: "error",
        message: `${failure.title}. ${failure.sentence}`,
        details: failure.details,
        ...(failure.action === "retry" && {
          action: {
            label: "Retry",
            run: () => performSetTrashed(reference, value),
          },
        }),
      });
    } finally {
      setPending(false);
    }
  }

  async function setTrashed(
    reference: string,
    value: boolean,
    options?: SetTicketTrashedOptions,
  ) {
    if (!value) {
      await performSetTrashed(reference, false);
      return;
    }
    await ownerEnding.guard(
      {
        owner: { kind: "ticket", id: reference },
        name: options?.title,
        action: "trash",
        returnFocus: options?.returnFocus,
        resolveReturnFocus: options?.resolveReturnFocus,
      },
      () => performSetTrashed(reference, true),
    );
  }

  return {
    pending: pending || ownerEnding.pending,
    setTrashed,
    dialog: ownerEnding.dialog,
  };
}
