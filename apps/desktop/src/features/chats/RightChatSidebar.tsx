import {
  useCallback,
  useLayoutEffect,
  useRef,
  useState,
  type RefObject,
} from "react";
import { X } from "lucide-react";
import { Disclosure } from "@/components/ui/disclosure";
import { IconButton } from "@/components/ui/icon-button";
import { Sheet, SheetContent, SheetTitle } from "@/components/ui/sheet";
import { ContextGroup, FolderGroup } from "@/features/chats/ChatContext";
import type {
  ChangedFile,
  ChatAttachment,
  ChatSnapshot,
  TranscriptItem,
} from "@/features/chats/client";
import { RecordChip } from "@/features/chats/LinkPicker";
import { runningPlan } from "@/features/chats/reports";
import {
  SubAgentTree,
  type AgentTreeState,
} from "@/features/chats/SubAgentTree";
import { SentAttachment } from "@/features/chats/Transcript";
import { FileRow, PlanSteps } from "@/features/chats/TurnReports";
import type { AgentBranch } from "@/features/chats/sub-agents";

type DockSection = "files" | "plan" | "context";

function conversationFiles(items: readonly TranscriptItem[]) {
  const files = new Map<string, ChangedFile>();
  const attachments = new Map<string, ChatAttachment>();
  for (const item of items) {
    if (item.kind === "files")
      for (const file of item.files) files.set(file.open_path, file);
    if (item.kind === "user")
      for (const file of item.attachments ?? []) attachments.set(file.id, file);
  }
  return { files: [...files.values()], attachments: [...attachments.values()] };
}

export function RightChatSidebar({
  id,
  snapshot,
  branches,
  selected,
  select,
  close,
  open,
  beside,
  drawerHost,
  returnFocus,
  onOpenFile,
  onOpenAttachment,
}: {
  id: string;
  snapshot: ChatSnapshot;
  branches: AgentBranch[];
  selected: string | null;
  select: (id: string | null) => void;
  close: () => void;
  open: boolean;
  beside: boolean;
  drawerHost: HTMLDivElement | null;
  returnFocus: RefObject<HTMLButtonElement | null>;
  onOpenFile: (path: string) => Promise<void>;
  onOpenAttachment: (file: ChatAttachment) => Promise<void>;
}) {
  const { chat, items } = snapshot;
  const [tree, setTree] = useState<AgentTreeState>(() => ({
    filter: "all",
    showEarlier: false,
    expanded: new Map(),
  }));
  const { files, attachments } = conversationFiles(items);
  const fileCount = files.length + attachments.length;
  const plan = runningPlan(items);
  const hasPlan = !!plan?.steps.length;
  const hasContext = !!(chat.folder.path || chat.links.length || chat.context);
  const [dock, setDock] = useState<DockSection | null>(() =>
    fileCount ? "files" : hasPlan ? "plan" : hasContext ? "context" : null,
  );
  const changeDock = (section: DockSection) => (next: boolean) =>
    setDock(next ? section : null);
  const contextLinks = useRef<HTMLDivElement>(null);
  const drawerTitle = useRef<HTMLHeadingElement>(null);
  const ticketOpener = useRef<{ reference: string; beside: boolean } | null>(
    null,
  );
  const restoreTicketLink = useCallback(() => {
    const opener = ticketOpener.current;
    ticketOpener.current = null;
    if (!opener?.beside) return false;
    const chip = [
      ...(contextLinks.current?.querySelectorAll<HTMLButtonElement>(
        "[data-chat-ticket-link]",
      ) ?? []),
    ].find((element) => element.dataset.chatTicketLink === opener.reference);
    if (!chip || chip.closest('[hidden], [inert], [aria-hidden="true"]'))
      return false;
    chip.focus({ preventScroll: true });
    return true;
  }, []);
  useLayoutEffect(() => {
    const opener = ticketOpener.current;
    if (!opener) return;
    if (beside) {
      opener.beside = true;
      return;
    }
    if (!opener.beside || !open) return;
    if (drawerHost) return; // The remounted dialog restores focus in onOpenAutoFocus.
    // The ticket changes the Chat width. Wait for the restored rail to take
    // its place after the workspace restores its own focus.
    const frame = window.requestAnimationFrame(() => {
      if (!ticketOpener.current?.beside || restoreTicketLink()) return;
      returnFocus.current
        ?.closest(".chat-layout")
        ?.querySelector<HTMLElement>("#chat-heading")
        ?.focus({ preventScroll: true });
    });
    return () => window.cancelAnimationFrame(frame);
  }, [beside, drawerHost, open, restoreTicketLink, returnFocus]);
  const content = (
    <>
      <div className="detail-header">
        {drawerHost ? (
          <SheetTitle ref={drawerTitle} tabIndex={-1}>
            Chat details
          </SheetTitle>
        ) : (
          <h2 className="font-semibold">Chat details</h2>
        )}
        <IconButton label="Hide Chat details" onClick={close}>
          <X aria-hidden />
        </IconButton>
      </div>
      {!!branches.length && (
        <SubAgentTree
          chat={chat}
          branches={branches}
          selected={selected}
          select={select}
          state={tree}
          setState={setTree}
        />
      )}
      {!!(fileCount || hasPlan || hasContext) && (
        <div
          className="chat-details-dock"
          data-full-height={branches.length === 0 || undefined}
        >
          {fileCount > 0 && (
            <Disclosure
              label="Files & Attachments"
              count={fileCount}
              open={dock === "files"}
              onOpenChange={changeDock("files")}
            >
              <ul className="chat-details-files">
                {files.map((file) => (
                  <FileRow
                    key={file.open_path}
                    file={file}
                    onOpen={onOpenFile}
                  />
                ))}
                {attachments.map((file) => (
                  <SentAttachment
                    key={file.id}
                    file={file}
                    variant="ghost"
                    exportAttachment={onOpenAttachment}
                  />
                ))}
              </ul>
            </Disclosure>
          )}
          {plan && hasPlan && (
            <Disclosure
              label="Plan"
              count={`${plan.steps.filter((step) => step.status === "completed").length}/${plan.steps.length}`}
              open={dock === "plan"}
              onOpenChange={changeDock("plan")}
            >
              <PlanSteps steps={plan.steps} />
            </Disclosure>
          )}
          {hasContext && (
            <Disclosure
              label="Context"
              open={dock === "context"}
              onOpenChange={changeDock("context")}
            >
              <div className="chat-details-context">
                <FolderGroup chat={chat} />
                {!!chat.links.length && (
                  <div
                    ref={contextLinks}
                    role="group"
                    aria-label="Linked records"
                    className="chat-details-links"
                  >
                    {chat.links.map((record) => (
                      <RecordChip
                        key={`${record.kind}:${record.id}`}
                        record={record}
                        chatTitle={chat.title}
                        backLabel={`Back to ${chat.title}`}
                        beforeOpenTicket={(reference) => {
                          ticketOpener.current = { reference, beside: false };
                        }}
                      />
                    ))}
                  </div>
                )}
                {chat.context && <ContextGroup context={chat.context} />}
              </div>
            </Disclosure>
          )}
        </div>
      )}
    </>
  );
  return drawerHost ? (
    <Sheet
      open={open}
      onOpenChange={(next) => {
        if (!next) close();
      }}
    >
      <SheetContent
        id={id}
        container={drawerHost}
        data-chat-sidebar="drawer"
        showCloseButton={false}
        returnFocus={returnFocus}
        onOpenAutoFocus={(event) => {
          if (!ticketOpener.current?.beside) return;
          event.preventDefault();
          if (!restoreTicketLink()) drawerTitle.current?.focus();
        }}
        aria-describedby={undefined}
      >
        {content}
      </SheetContent>
    </Sheet>
  ) : open ? (
    <aside id={id} data-chat-sidebar="rail" aria-label="Chat details">
      {content}
    </aside>
  ) : null;
}
