import { useRef, useState } from "react";
import {
  useStatusLine,
  type StatusLine,
} from "@/components/ui/use-status-line";
import type { Ticket } from "@/lib/api/client";
import { toFailure } from "@/lib/api/bridge-failure";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";

/** One outcome surface, with the original operation retained for an explicit Retry. */
export function useInboxAction(
  reload: (returned?: Ticket) => void | Promise<void>,
  sharedLine?: StatusLine,
  concurrent = false,
) {
  const paneLine = useStatusLine();
  const line = sharedLine ?? paneLine;
  const busy = useRef(0);
  const [pending, setPending] = useState(false);
  function showFailure(
    failure: FailureDescription,
    retry: () => Promise<void>,
  ) {
    line.show({
      tone: "error",
      message: `${failure.title}. ${failure.sentence}`,
      details: failure.details,
      ...(failure.action === "retry" && {
        action: { label: "Retry", run: retry },
      }),
    });
  }
  async function perform(
    /** Words that name what was written are read from the returned Ticket. */
    message: string | ((written: Ticket | undefined) => string),
    action: () => Promise<Ticket | void>,
    undo?: () => Promise<Ticket | void>,
    failureAction = "save the Inbox action",
    afterUndo?: { action: string; run: () => Promise<void> },
  ) {
    if (busy.current > 0 && !concurrent) return;
    // What an Undo leaves to do once its write was reported. Its failure is its
    // own: the write landed, so the line must not say the Undo failed.
    const followUp = async () => {
      if (!afterUndo) return;
      try {
        await afterUndo.run();
      } catch (reason) {
        showFailure(describeFailure(reason, afterUndo.action), followUp);
      }
    };
    const retry = async () => {
      busy.current += 1;
      setPending(true);
      try {
        const written = (await action()) ?? undefined;
        await reload(written);
        if (undo)
          line.show({
            message: typeof message === "string" ? message : message(written),
            undo: async () => {
              try {
                await reload((await undo()) ?? undefined);
              } catch (reason) {
                if (toFailure(reason).kind === "conflict") await reload();
                throw reason;
              }
              await followUp();
            },
          });
      } catch (reason) {
        const failure = describeFailure(reason, failureAction);
        if (failure.code === "conflict") await reload();
        showFailure(failure, retry);
      } finally {
        busy.current -= 1;
        setPending(busy.current > 0);
      }
    };
    await retry();
  }
  return { pending, perform };
}
