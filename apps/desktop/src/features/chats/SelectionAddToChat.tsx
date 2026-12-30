import { useEffect, useRef, useState } from "react";
import { lazyView } from "@/app/lazy-view";
import { addQuote } from "@/features/chats/quotes";
import {
  ADD_TO_CHAT_REQUEST,
  readSelection,
  type Selected,
} from "@/features/chats/selection-source";

const SETTLE_MS = 250;
/** How long the ⌘L hint stays when nothing is selected. */
const HINT_MS = 2500;

const LazySelectionAddToChatBar = lazyView(() =>
  import("@/features/chats/SelectionAddToChatBar").then(
    (module) => module.SelectionAddToChatBar,
  ),
);

/**
 * Add to chat: a small bar at the end of selected rendered text, and ⌘L
 * (Ctrl+L), open a flat menu of up to four Chats, those linked to the source
 * first, then New Chat. Picking one adds the selection to its composer as a
 * quote with its source record, to link when sent; nothing is sent. The bar
 * never takes focus.
 */
export function SelectionAddToChat() {
  const [selected, setSelected] = useState<Selected | null>(null);
  const [open, setOpen] = useState(false);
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
      if (readSelection()) {
        void LazySelectionAddToChatBar.preload({ speculative: true }).catch(
          () => {},
        );
      }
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

  const handleOpenChange = (next: boolean) => {
    menuOpen.current = next;
    setOpen(next);
  };
  const clearSelection = () => {
    menuOpen.current = false;
    setOpen(false);
    setSelected(null);
  };

  return (
    <>
      {(selected !== null || hint) && (
        <LazySelectionAddToChatBar
          selected={selected}
          hint={hint}
          open={open}
          onOpenChange={handleOpenChange}
          onAnnounce={setAnnounce}
          onClearSelection={clearSelection}
        />
      )}
      <div className="sr-only" aria-live="polite">
        {!selected && hint ? "Select text to add it to a Chat" : announce}
      </div>
    </>
  );
}
