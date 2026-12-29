import { useEffect, useEffectEvent, useRef, useState } from "react";
import { MessageSquarePlus, SquarePen } from "@/lib/icons";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Tooltip } from "@/components/ui/tooltip";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { KEEP_NOTE } from "@/features/chats/board-chat";
import "./shared-notes.css";
import { useChatClient, type ChatSummary } from "@/features/chats/client";
import { ChatStatus } from "@/features/chats/ChatStatus";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { statusLabel } from "@/features/chats/model";
import { addQuote, NEW_CHAT } from "@/features/chats/quotes";
import { useChatRequests } from "@/features/chats/chat-contexts";
import { BAR_HEIGHT } from "@/features/chats/selection-bar";
import {
  ADD_TO_CHAT_REQUEST,
  readSelection,
  type Selected,
} from "@/features/chats/selection-source";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";

const SETTLE_MS = 250;
/** How long the ⌘L hint stays when nothing is selected. */
const HINT_MS = 2500;
const MAX_CHATS = 4;

/** Why a Chat cannot take the quote now, for a linked Chat shown disabled. */
const blocked = (chat: ChatSummary) =>
  chat.problem === "folder_missing" && !chat.problem_past
    ? "Folder missing"
    : null;

/**
 * Add to chat: a small bar at the end of selected rendered text, and ⌘L
 * (Ctrl+L), open a flat menu of up to four Chats, those linked to the source
 * first, then New Chat. Picking one adds the selection to its composer as a
 * quote with its source record, to link when sent; nothing is sent. The bar
 * never takes focus.
 */
export function SelectionAddToChat() {
  const client = useChatClient();
  const { requestChat } = useChatRequests();
  const [selected, setSelected] = useState<Selected | null>(null);
  const [open, setOpen] = useState(false);
  const [chats, setChats] = useState<{ chat: ChatSummary; linked: boolean }[]>(
    [],
  );
  const [announce, setAnnounce] = useState("");
  /** LIVE-19: ⌘L with nothing selected says how to use it, briefly. */
  const [hint, setHint] = useState(false);
  const menuOpen = useRef(false);
  useEffect(() => {
    if (!hint) return;
    const timer = window.setTimeout(() => setHint(false), HINT_MS);
    return () => window.clearTimeout(timer);
  }, [hint]);

  useEffect(() => {
    let timer = 0;
    const settle = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        if (!menuOpen.current) setSelected(readSelection());
      }, SETTLE_MS);
    };
    // `given` is the selection the right-click menu opened on, kept in case
    // moving focus into the menu has dropped it.
    const addToChat = (given: Selected | null = null) => {
      const now = readSelection() ?? given;
      if (!now) return;
      const beside = now.element.closest<HTMLElement>("[data-board-chat]");
      if (beside) {
        addQuote(beside.dataset["boardChat"]!, {
          source: now.source,
          text: now.text,
          record: now.record,
        });
        window.getSelection()?.removeAllRanges();
        setSelected(null);
        return;
      }
      setHint(false);
      setSelected(now);
      menuOpen.current = true;
      setOpen(true);
    };
    const onRequest = (event: Event) =>
      addToChat((event as CustomEvent<Selected | null>).detail);
    const shortcut = (event: KeyboardEvent) => {
      if (
        event.key.toLowerCase() !== "l" ||
        !(event.metaKey || event.ctrlKey) ||
        event.shiftKey ||
        event.altKey
      )
        return;
      if (!readSelection()) {
        // Only where there is text that could be added; elsewhere ⌘L is not ours.
        // A board with notes selected takes ⌘L for them.
        if (
          !document.querySelector("[data-chat-source]") ||
          document.querySelector("[data-takes-add-to-chat]")
        )
          return;
        event.preventDefault();
        setHint(true);
        return;
      }
      event.preventDefault();
      addToChat();
    };
    document.addEventListener("selectionchange", settle);
    document.addEventListener("keydown", shortcut);
    document.addEventListener(ADD_TO_CHAT_REQUEST, onRequest);
    return () => {
      window.clearTimeout(timer);
      document.removeEventListener("selectionchange", settle);
      document.removeEventListener("keydown", shortcut);
      document.removeEventListener(ADD_TO_CHAT_REQUEST, onRequest);
    };
  }, []);

  const record = selected?.record ?? null;
  const recordKey = record ? `${record.kind}:${record.id}` : "";
  // The selected record's Chats, read when the record changes (`recordKey`).
  const linkedChats = useEffectEvent(() =>
    record ? client.linkedTo(record) : Promise.resolve([]),
  );
  useEffect(() => {
    if (!open) return;
    let current = true;
    Promise.all([linkedChats(), client.listChats("active")]).then(
      ([mine, recent]) => {
        if (!current) return;
        const rows = mine.map((chat) => ({ chat, linked: true }));
        for (const chat of recent)
          if (!blocked(chat) && !rows.some((row) => row.chat.id === chat.id))
            rows.push({ chat, linked: false });
        setChats(rows.slice(0, MAX_CHATS));
      },
      () => current && setChats([]),
    );
    return () => {
      current = false;
    };
  }, [client, open, recordKey]);

  if (!selected)
    return (
      <>
        {hint && (
          <p className="add-to-chat-hint">Select text to add it to a Chat</p>
        )}
        <div className="sr-only" aria-live="polite">
          {hint ? "Select text to add it to a Chat" : announce}
        </div>
      </>
    );
  // Beside a board the words go straight to its Chat, or onto the board.
  const stage = selected.element.closest<HTMLElement>("[data-board-chat]");
  const quote = (chatId: string) => {
    addQuote(chatId, {
      source: selected.source,
      text: selected.text,
      record: selected.record,
    });
    setAnnounce(`Quote from ${selected.source} added. Not sent.`);
    setSelected(null);
  };
  return (
    <>
      <div
        className="add-to-chat-bar"
        // While its menu is open the menu takes the bar's place (P3).
        data-open={open || undefined}
        data-beside={stage ? "" : undefined}
        style={{ left: selected.left, top: selected.top }}
        // Keeps the selection: the bar never takes focus from the text.
        onMouseDown={(event) => event.preventDefault()}
      >
        {stage ? (
          <>
            <Button
              variant="ghost"
              size="compact"
              tabIndex={-1}
              aria-keyshortcuts={ariaKeyShortcuts("add-to-chat")}
              onClick={() => quote(stage.dataset["boardChat"]!)}
            >
              <MessageSquarePlus aria-hidden="true" />
              Add to chat
              <ButtonKeyHint>{shortcutLabel("add-to-chat")}</ButtonKeyHint>
            </Button>
            <hr />
            <Button
              variant="ghost"
              size="compact"
              tabIndex={-1}
              onClick={() => {
                stage.dispatchEvent(
                  new CustomEvent(KEEP_NOTE, { detail: selected.text }),
                );
                window.getSelection()?.removeAllRanges();
                setSelected(null);
              }}
            >
              <DesktopIcon name="Note" size={14} />
              Save as note
            </Button>
          </>
        ) : (
          <DropdownMenu
            open={open}
            onOpenChange={(next) => {
              menuOpen.current = next;
              setOpen(next);
            }}
          >
            <Tooltip
              content="Add to chat"
              shortcut={shortcutLabel("add-to-chat")}
            >
              <DropdownMenuTrigger asChild>
                <Button
                  variant="ghost"
                  size="compact"
                  tabIndex={-1}
                  aria-keyshortcuts={ariaKeyShortcuts("add-to-chat")}
                >
                  <MessageSquarePlus aria-hidden="true" />
                  Add to chat
                  <ButtonKeyHint>{shortcutLabel("add-to-chat")}</ButtonKeyHint>
                </Button>
              </DropdownMenuTrigger>
            </Tooltip>
            <DropdownMenuContent
              // Grows away from the selection from where the bar was, covering
              // the bar instead of stacking a second layer under it.
              side={selected.side}
              sideOffset={-BAR_HEIGHT}
              align="start"
              collisionPadding={8}
              onCloseAutoFocus={(event) => {
                // Escape returns to the text the quote came from.
                event.preventDefault();
                selected.element.focus?.();
              }}
            >
              {chats.map(({ chat, linked }) => {
                const reason = linked ? blocked(chat) : null;
                return (
                  <DropdownMenuItem
                    key={chat.id}
                    disabled={Boolean(reason)}
                    onSelect={() => {
                      quote(chat.id);
                      requestChat({
                        kind: "open",
                        chatId: chat.id,
                        retention: chat.retention,
                      });
                    }}
                  >
                    <HarnessMark
                      harness={chat.harness_id}
                      name={chat.harness_name}
                      className="linked-chats-mark"
                      decorative
                    />
                    <span className="linked-chats-item">
                      <span className="linked-chats-item-title">
                        {chat.title}
                      </span>
                      {reason ? (
                        <span className="chat-status">
                          <span className="chat-status-word">{reason}</span>
                        </span>
                      ) : (
                        <ChatStatus
                          status={{
                            ...chat.status,
                            word: statusLabel(chat.status),
                            detail: null,
                          }}
                          activity={chat.activity}
                          spinner
                        />
                      )}
                    </span>
                  </DropdownMenuItem>
                );
              })}
              {chats.length > 0 && <DropdownMenuSeparator />}
              <DropdownMenuItem
                onSelect={() => {
                  quote(NEW_CHAT);
                  requestChat({ kind: "new" });
                }}
              >
                <SquarePen aria-hidden />
                New Chat
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        )}
      </div>
      <div className="sr-only" aria-live="polite">
        {announce}
      </div>
    </>
  );
}
