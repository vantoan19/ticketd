import { useEffect, useRef } from "react";
import { Copy, MessageSquarePlus, Quote, SquarePen } from "@/lib/icons";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import {
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuShortcut,
} from "@/components/ui/context-menu";
import {
  requestAddToChat,
  type Selected,
} from "@/features/chats/selection-source";
import {
  markdownQuote,
  quotedPassage,
  requestNewTicket,
} from "@/features/tickets/new-ticket-request";
import { useCopyText } from "@/components/ui/use-copy-text";
import {
  clearSelectionPaint,
  paintSelection,
  restoreSelection,
} from "@/lib/selection-highlight";
import { chordLabel, shortcutLabel } from "@/lib/shortcuts";

export type SelectionMenuRequest = {
  seq: number;
  text: string;
  link: string | null;
  project: string | null;
  selection: Selected | null;
  blocked: string | null;
  ranges: Range[];
  clientX: number;
  clientY: number;
};

export function SelectionContextMenuHost({
  request,
}: {
  request: SelectionMenuRequest;
}) {
  const anchor = useRef<HTMLSpanElement>(null);
  const lastSeq = useRef(0);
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

  useEffect(() => {
    if (request.seq === lastSeq.current) return;
    lastSeq.current = request.seq;
    anchor.current?.dispatchEvent(
      new MouseEvent("contextmenu", {
        bubbles: true,
        cancelable: true,
        clientX: request.clientX,
        clientY: request.clientY,
      }),
    );
  }, [request]);

  return (
    <ContextMenuTarget
      label="Selection actions"
      ring="chip"
      selected
      eager
      onOpenChange={(open) => {
        if (open) {
          pressedOutside.current = false;
          paintSelection(request.ranges);
          return;
        }
        clearSelectionPaint();
        // Escape or a choice leaves the person's selection as it was; a click
        // elsewhere has chosen its own.
        if (!pressedOutside.current) {
          const saved = request.ranges;
          requestAnimationFrame(() => restoreSelection(saved));
        }
      }}
      menu={() => <SelectionRows opened={request} />}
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

function SelectionRows({ opened }: { opened: SelectionMenuRequest }) {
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
