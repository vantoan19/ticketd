import { useEffect, useRef } from "react";
import {
  Copy,
  MessageSquarePlus,
  Quote,
  SquarePen,
} from "@/features/chats/icons";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import {
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuShortcut,
} from "@/components/ui/context-menu";
import {
  readSelection,
  requestAddToChat,
  type Selected,
} from "@/features/chats/selection-source";
import {
  markdownQuote,
  newTicketBlockedReason,
  quotedPassage,
  requestNewTicket,
} from "@/features/tickets/new-ticket-request";
import { useCopyText } from "@/components/ui/use-copy-text";
import { setSelectionMenuHandler } from "@/lib/context-menu-policy";
import {
  clearSelectionPaint,
  paintSelection,
  restoreSelection,
  snapshotSelection,
} from "@/lib/selection-highlight";
import { chordLabel, shortcutLabel } from "@/lib/shortcuts";

type Opened = {
  text: string;
  link: string | null;
  project: string | null;
  selection: Selected | null;
  blocked: string | null;
};

/**
 * The right-click menu of selected read-only text (description, Document,
 * Activity update, Chat response): Copy, Copy as Markdown quote, Add to chat,
 * Create ticket from selection. Mounted once. It opens at the pointer through
 * the right-click policy's selection handler, over an invisible anchor, and as a ContextMenuTarget it
 * wears the same menu, and sets `body[data-ctx-open]` so the floating Add to
 * chat bar steps aside while it is open and returns when it closes.
 */
export function SelectionContextMenu() {
  const anchor = useRef<HTMLSpanElement>(null);
  // The selection's ranges when the menu opened, painted while it is open.
  const ranges = useRef<Range[]>([]);
  // Set when a press lands outside the menu while it is open.
  const pressedOutside = useRef(false);
  useEffect(() => {
    const press = (event: PointerEvent) => {
      const target = event.target instanceof Element ? event.target : null;
      if (!target?.closest('[data-slot^="context-menu"]'))
        pressedOutside.current = true;
    };
    document.addEventListener("pointerdown", press, true);
    return () => document.removeEventListener("pointerdown", press, true);
  }, []);
  const opened = useRef<Opened>({
    text: "",
    link: null,
    project: null,
    selection: null,
    blocked: null,
  });
  useEffect(() => {
    const open = (event: MouseEvent, text: string) => {
      const source = readSelection();
      ranges.current = snapshotSelection();
      opened.current = {
        text,
        link: source?.link ?? null,
        project: source?.project ?? null,
        selection: source,
        blocked: newTicketBlockedReason(),
      };
      event.preventDefault();
      anchor.current?.dispatchEvent(
        new MouseEvent("contextmenu", {
          bubbles: true,
          cancelable: true,
          clientX: event.clientX,
          clientY: event.clientY,
        }),
      );
    };
    // The shell guard and every ContextMenuTarget route a right-click on
    // selected read-only text here (level 3 of the right-click order).
    setSelectionMenuHandler(open);
    return () => {
      setSelectionMenuHandler(null);
    };
  }, []);
  return (
    <ContextMenuTarget
      label="Selection actions"
      ring="chip"
      selected
      onOpenChange={(open) => {
        if (open) {
          pressedOutside.current = false;
          paintSelection(ranges.current);
          return;
        }
        clearSelectionPaint();
        // Escape or a choice leaves the person's selection as it was; a click
        // elsewhere has chosen its own.
        if (!pressedOutside.current) {
          const saved = ranges.current;
          requestAnimationFrame(() => restoreSelection(saved));
        }
      }}
      menu={() => <SelectionRows opened={opened.current} />}
    >
      <span
        ref={anchor}
        aria-hidden="true"
        data-selection-menu-anchor=""
        style={{
          position: "fixed",
          left: 0,
          top: 0,
          width: 0,
          height: 0,
          pointerEvents: "none",
        }}
      />
    </ContextMenuTarget>
  );
}

function SelectionRows({ opened }: { opened: Opened }) {
  const { text, link, project, selection } = opened;
  const copy = useCopyText();
  return (
    <>
      <ContextMenuItem onSelect={() => copy("selection", text)}>
        <Copy aria-hidden />
        Copy
        <ContextMenuShortcut>{chordLabel(["Mod", "C"])}</ContextMenuShortcut>
      </ContextMenuItem>
      <ContextMenuItem
        onSelect={() => copy("Markdown quote", markdownQuote(text))}
      >
        <Quote aria-hidden />
        Copy as Markdown quote
      </ContextMenuItem>
      <ContextMenuSeparator />
      {selection && (
        <ContextMenuItem onSelect={() => requestAddToChat(selection)}>
          <MessageSquarePlus aria-hidden />
          Add to chat
          <ContextMenuShortcut>
            {shortcutLabel("add-to-chat")}
          </ContextMenuShortcut>
        </ContextMenuItem>
      )}
      <ContextMenuItem
        disabled={Boolean(opened.blocked)}
        {...(opened.blocked && { reason: opened.blocked })}
        onSelect={() =>
          void requestNewTicket({
            body: quotedPassage(text, link, selection?.update ?? null),
            project,
            reference: link?.match(/ticketd:\/\/ticket\/([^)]+)/)?.[1] ?? null,
          })
        }
      >
        <SquarePen aria-hidden />
        Create ticket from selection…
      </ContextMenuItem>
    </>
  );
}
