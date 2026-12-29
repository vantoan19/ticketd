import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Power } from "@/lib/icons";
import { DialogShell } from "@/components/ui/dialog-shell";
import {
  useChatClient,
  type ChatOverview,
  type OpenRequest,
  type Stopping,
} from "@/features/chats/client";
import { keepUnchanged } from "@/lib/workspace-reads";
import { stoppingText } from "@/features/chats/stopping-text";
import {
  ChatFeatureContext,
  ChatOverviewContext,
  ChatRequestsContext,
  NO_CHAT_OVERVIEW,
  TicketAgentDigestContext,
} from "@/features/chats/chat-contexts";
import { discardChatDrafts } from "@/features/chats/drafts";
import { SelectionAddToChat } from "@/features/chats/SelectionAddToChat";
import { SelectionContextMenu } from "@/features/chats/SelectionContextMenu";
import type { ChatRequest } from "@/features/chats/ticket-chat";
import { OwnerEndingProvider } from "@/features/tabs/owner-ending";
import { usePreferences } from "@/lib/preferences";
import "@/features/chats/chat-shell.css";
import "@/features/chats/ticket-chats.css";

function quitText({ chats, runs }: Stopping) {
  const { subject, one } = stoppingText(chats, runs);
  const them = one ? "it" : "them";
  return `${subject} still working. Quitting stops ${them}. Closing the window instead keeps ${them} running.`;
}

/**
 * Shares Chat navigation, counts from the host, and the confirmation shown
 * when Quit would stop working Chats.
 */
export function ChatProvider({ children }: { children: ReactNode }) {
  const client = useChatClient();
  const [overview, setOverview] = useState<ChatOverview>(NO_CHAT_OVERVIEW);
  const [revision, setRevision] = useState(0);
  const [workspaceGeneration, setWorkspaceGeneration] = useState(0);
  const currentWorkspace = useRef(0);
  const [openRequest, setOpenRequest] = useState<{
    request: OpenRequest;
    n: number;
  } | null>(null);
  const [chatRequest, setChatRequest] = useState<{
    request: ChatRequest;
    n: number;
  } | null>(null);
  const { notifyChats } = usePreferences();
  const [quitting, setQuitting] = useState<Stopping | null>(null);

  useEffect(() => {
    const stopQuit = client.onQuitRequested((stopping) => {
      // Nothing is working: there is nothing to confirm.
      if (stopping.chats + stopping.runs === 0) void client.answerQuit(true);
      else setQuitting(stopping);
    });
    return stopQuit;
  }, [client]);

  useEffect(() => {
    let current = true;
    let receivedEvent = false;
    const stillCurrent = () =>
      current && currentWorkspace.current === workspaceGeneration;
    const apply = (next: ChatOverview) => {
      if (!stillCurrent()) return;
      // What did not change keeps its object, so only the labels that moved are drawn again.
      setOverview((previous) =>
        keepUnchanged(
          previous,
          next.ticket_agents == null && previous.ticket_agents
            ? { ...next, ticket_agents: previous.ticket_agents }
            : next,
        ),
      );
      setRevision((count) => count + 1);
    };
    const stop = client.subscribeOverview((next) => {
      receivedEvent = true;
      apply(next);
    });
    client.overview().then(
      (next) => {
        if (!receivedEvent) apply(next);
      },
      () => {},
    );
    const stopOpen = client.onOpenRequested(
      (request) =>
        stillCurrent() &&
        setOpenRequest((last) => ({ request, n: (last?.n ?? 0) + 1 })),
    );
    return () => {
      current = false;
      stop();
      stopOpen();
    };
  }, [client, workspaceGeneration]);

  // Pass the saved notification choice to the backend.
  useEffect(() => {
    void client.setNotify(notifyChats).catch(() => {});
  }, [client, notifyChats]);

  const requests = useMemo(
    () => ({
      workspaceGeneration,
      openRequest,
      chatRequest,
      replaceWorkspace: () => {
        currentWorkspace.current += 1;
        discardChatDrafts(client);
        setOverview(NO_CHAT_OVERVIEW);
        setWorkspaceGeneration(currentWorkspace.current);
        setOpenRequest(null);
        setChatRequest(null);
      },
      requestChat: (request: ChatRequest) =>
        setChatRequest((last) => ({ request, n: (last?.n ?? 0) + 1 })),
    }),
    [client, workspaceGeneration, openRequest, chatRequest],
  );
  const { needs_you, unread, app_icon, working } = overview;
  const counts = useMemo(
    () => ({ needs_you, unread, app_icon, working }),
    [needs_you, unread, app_icon, working],
  );
  const feature = useMemo(
    () => ({ overview, revision, ...requests }),
    [overview, revision, requests],
  );
  const answerQuit = (quit: boolean) => {
    setQuitting(null);
    void client.answerQuit(quit).catch(() => {});
  };
  return (
    <OwnerEndingProvider>
      <ChatOverviewContext value={counts}>
        <ChatRequestsContext value={requests}>
          <ChatFeatureContext value={feature}>
            <TicketAgentDigestContext value={overview.ticket_agents ?? null}>
              {children}
            </TicketAgentDigestContext>
            <SelectionAddToChat />
            <SelectionContextMenu />
            <DialogShell
              open={quitting !== null}
              onOpenChange={(open) => {
                if (!open) answerQuit(false);
              }}
              size="sm"
              title="Quit ticketd?"
              primaryLabel="Quit"
              primaryIcon={<Power />}
              primaryVariant="destructive"
              blockedReason={null}
              onSubmit={() => answerQuit(true)}
            >
              {quitting && (
                <p className="chat-dialog-text">{quitText(quitting)}</p>
              )}
              <p className="chat-fine">
                History and queued messages are kept. Nothing restarts by itself
                next time.
              </p>
            </DialogShell>
          </ChatFeatureContext>
        </ChatRequestsContext>
      </ChatOverviewContext>
    </OwnerEndingProvider>
  );
}
