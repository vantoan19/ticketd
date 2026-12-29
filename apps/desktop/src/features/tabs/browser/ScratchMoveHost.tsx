import { useContext, useEffect, useState } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { useChatClient } from "@/features/chats/client";
import { useChatRequests } from "@/features/chats/chat-contexts";
import { PlanNavigation } from "@/features/documents/navigation";
import { TicketNavigation } from "@/features/tickets/navigation";
import { RecordPicker, type PickRecord } from "@/features/tickets/RecordPicker";
import { windowClient } from "@/lib/api/window";
import {
  useScratchBrowserClient,
  type ScratchMoveRequest,
} from "@/lib/api/scratch-browser";
import { searchMatch } from "@/lib/search-match";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { useOptionalMainObjectTabs } from "../main-object-tabs-context";
import { openBrowserTab } from "../open-browser-tab";
import "./scratch-move.css";

type Target =
  | { kind: "chat"; id: string }
  | { kind: "ticket"; reference: string }
  | { kind: "plan"; id: string };

/** Chats listed before anything is typed, so tickets and Plans stay in view. */
const RECENT_CHATS = 3;

/**
 * Mounted once in the main window. A scratch Browser window asks where its
 * page should go; the person picks a Chat, ticket or Plan, the page opens as a
 * Browser tab in that object's Tabs panel, the main window shows the object,
 * and the scratch window closes. Cancelling leaves the scratch window as it is.
 */
export function ScratchMoveHost() {
  const scratch = useScratchBrowserClient();
  const chatClient = useChatClient();
  const chat = useChatRequests();
  const mainTabs = useOptionalMainObjectTabs();
  const openTicket = useContext(TicketNavigation);
  const openPlan = useContext(PlanNavigation);
  const revision = useWorkspaceChange();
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

  const move = (target: Target) => {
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
      {request && (
        <RecordPicker
          things="Chats, tickets and Plans"
          placeholder="Search by title or reference"
          revision={revision}
          search={async (query) => {
            const [chats, records] = await Promise.all([
              chatClient.listChats("active"),
              chatClient.searchRecords(query),
            ]);
            const found: (PickRecord & { target: Target })[] = [];
            const matching = chats.filter(
              (item) => !query || searchMatch(item.title, query) !== null,
            );
            for (const item of query
              ? matching
              : matching.slice(0, RECENT_CHATS)) {
              found.push({
                kind: "chat",
                key: `chat:${item.id}`,
                title: item.title,
                target: { kind: "chat", id: item.id },
              });
            }
            for (const record of records) {
              if (record.kind === "ticket") {
                found.push({
                  kind: "ticket",
                  key: `ticket:${record.id}`,
                  reference: record.reference,
                  title: record.title,
                  status: record.status,
                  project_status: record.project_status,
                  target: { kind: "ticket", reference: record.reference },
                });
              } else if (record.kind === "plan") {
                found.push({
                  kind: "plan",
                  key: `plan:${record.id}`,
                  title: record.title,
                  target: { kind: "plan", id: record.id },
                });
              }
            }
            return {
              groups: [
                { ...(!query && { heading: "Recent" }), records: found },
              ],
            };
          }}
          onPick={({ target }) => move(target)}
          empty={(query) =>
            query
              ? `No Chat, ticket or Plan matches “${query}”`
              : "No Chats, tickets or Plans yet"
          }
        />
      )}
    </DialogShell>
  );
}
