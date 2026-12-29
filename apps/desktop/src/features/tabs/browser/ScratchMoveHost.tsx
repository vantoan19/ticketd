import { useContext, useEffect, useState } from "react";
import { lazyView } from "@/app/lazy-view";
import { DialogShell } from "@/components/ui/dialog-shell";
import { useChatRequests } from "@/features/chats/chat-contexts";
import { PlanNavigation } from "@/features/documents/navigation";
import { TicketNavigation } from "@/features/tickets/navigation";
import { windowClient } from "@/lib/api/window";
import {
  useScratchBrowserClient,
  type ScratchMoveRequest,
} from "@/lib/api/scratch-browser";
import { useOptionalMainObjectTabs } from "../main-object-tabs-context";
import { openBrowserTab } from "../open-browser-tab";
import type { ScratchMoveTarget } from "./ScratchMovePicker";

const LazyScratchMovePicker = lazyView(() =>
  import("./ScratchMovePicker").then((module) => module.ScratchMovePicker),
);

/**
 * Mounted once in the main window. A scratch Browser window asks where its
 * page should go; the person picks a Chat, ticket or Plan, the page opens as a
 * Browser tab in that object's Tabs panel, the main window shows the object,
 * and the scratch window closes. Cancelling leaves the scratch window as it is.
 */
export function ScratchMoveHost() {
  const scratch = useScratchBrowserClient();
  const chat = useChatRequests();
  const mainTabs = useOptionalMainObjectTabs();
  const openTicket = useContext(TicketNavigation);
  const openPlan = useContext(PlanNavigation);
  const [request, setRequest] = useState<ScratchMoveRequest | null>(null);

  useEffect(() => {
    let live = true;
    let stop: (() => void) | undefined;
    void scratch
      .onMoveRequested((next) => {
        setRequest(next);
        void windowClient.focus();
      })
      .then((unlisten) => {
        if (live) stop = unlisten;
        else unlisten();
      });
    return () => {
      live = false;
      stop?.();
    };
  }, [scratch]);

  const move = (target: ScratchMoveTarget) => {
    if (!request) return;
    const { url, windowLabel } = request;
    setRequest(null);
    switch (target.kind) {
      case "chat":
        if (mainTabs) {
          openBrowserTab(
            mainTabs.registry.forOwner({ kind: "chat", id: target.id }),
            url,
            { keep: true },
          );
        }
        chat.requestChat({
          kind: "open",
          chatId: target.id,
          retention: "active",
        });
        break;
      case "ticket":
        if (mainTabs) {
          openBrowserTab(
            mainTabs.registry.forOwner({
              kind: "ticket",
              id: target.reference,
            }),
            url,
            { keep: true },
          );
        }
        openTicket?.(target.reference);
        break;
      case "plan":
        if (mainTabs) {
          openBrowserTab(
            mainTabs.registry.forOwner({ kind: "plan", id: target.id }),
            url,
            { keep: true },
          );
        }
        openPlan?.(target.id);
        break;
    }
    void scratch.close(windowLabel).catch(() => {});
  };

  return (
    <DialogShell
      open={request !== null}
      onOpenChange={(open) => {
        if (!open) setRequest(null);
      }}
      title="Move to Chat, ticket or Plan"
      size="sm"
      {...(request && {
        description: <span data-transfer-url="">{request.url}</span>,
      })}
      primaryLabel={null}
      blockedReason={null}
      onSubmit={() => {}}
    >
      {request && <LazyScratchMovePicker onPick={move} />}
    </DialogShell>
  );
}
