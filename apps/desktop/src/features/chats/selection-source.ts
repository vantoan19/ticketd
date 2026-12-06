import type { LinkRef } from "@/features/chats/client";
import { barPlacement } from "@/features/chats/selection-bar";

export type Selected = {
  text: string;
  source: string;
  record: LinkRef | null;
  element: HTMLElement;
  /** The source's Markdown link target and project, when it names them (`chatSource`). */
  link: string | null;
  project: string | null;
  /** Where the bar sits (barPlacement): above the first line, or below. */
  left: number;
  top: number;
  side: "top" | "bottom";
};

/** Asks Add to chat to take the current selection, as ⌘L does (the right-click menu's row). */
export const ADD_TO_CHAT_REQUEST = "ticketd:add-to-chat";
export const requestAddToChat = (selection: Selected | null = null) =>
  document.dispatchEvent(
    new CustomEvent<Selected | null>(ADD_TO_CHAT_REQUEST, {
      detail: selection,
    }),
  );

function parseRecord(value: string | undefined): LinkRef | null {
  const [kind, id] = (value ?? "").split(":");
  if (!id || (kind !== "ticket" && kind !== "document" && kind !== "project"))
    return null;
  return { kind, id };
}

const elementOf = (node: Node) =>
  node instanceof Element ? node : node.parentElement;

/**
 * The selection, when it lies inside one quotable source and nowhere editable.
 * A triple-click selects a block up to offset 0 of the block after it, which can
 * lie outside the source: what is selected is still only the source's text, so
 * the range is cut at the source's end.
 */
export function readSelection(): Selected | null {
  const selection = document.getSelection();
  if (!selection || selection.isCollapsed || selection.rangeCount === 0)
    return null;
  const text = selection.toString().trim();
  if (!text) return null;
  let range = selection.getRangeAt(0);
  const start = elementOf(range.startContainer);
  const source = start?.closest<HTMLElement>("[data-chat-source]");
  if (!source) return null;
  if (!source.contains(range.endContainer)) {
    const inside = range.cloneRange();
    inside.setEnd(source, source.childNodes.length);
    if (inside.toString().trim() !== text) return null;
    range = inside;
  }
  const element = elementOf(range.commonAncestorContainer);
  if (element?.closest("[contenteditable='true'], textarea, input"))
    return null;
  // Not every engine measures ranges (a test document does not); then the bar
  // sits at the source's corner.
  const rects =
    typeof range.getClientRects === "function" ? range.getClientRects() : [];
  const box = source.getBoundingClientRect();
  const first = rects[0] ?? box;
  const last = rects[rects.length - 1] ?? box;
  return {
    text,
    source: source.dataset.chatSource ?? "",
    record: parseRecord(source.dataset.chatRecord),
    element: source,
    link: source.dataset.chatLink ?? null,
    project: source.dataset.chatProject ?? null,
    ...barPlacement(first, last, {
      width: window.innerWidth || 0,
      height: window.innerHeight || 0,
    }),
  };
}

type Opener = (event: MouseEvent, text: string) => void;
let opener: Opener | null = null;

/** The mounted selection menu registers how it opens at a pointer; null when it unmounts. */
export const setSelectionMenuOpener = (next: Opener | null) => {
  opener = next;
};

/** Opens the selection menu at the pointer of a `contextmenu` event over selected text. */
export const openSelectionMenu: Opener = (event, text) => opener?.(event, text);
