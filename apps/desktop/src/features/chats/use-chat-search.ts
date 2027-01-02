import {
  createContext,
  useCallback,
  useContext,
  useEffectEvent,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type RefObject,
} from "react";
import type { ChatState } from "./client";
import type { TranscriptPart } from "./model";
import {
  chatMatchRanges,
  findChatMatches,
  moveMatch,
  STEP_TOOL_SEARCH_PREFIX,
  type ChatSearchMatch,
} from "./chat-transcript-tools";
import { useTranscriptDetail } from "./transcript-detail";
import "./chat-transcript-tools.css";

export type ChatSearch = {
  query: string;
  active: ChatSearchMatch | undefined;
  indexTicketResult(anchor: string, text: string): () => void;
};
export const ChatSearchContext = createContext<ChatSearch | null>(null);

export function useChatSearch(
  parts: readonly TranscriptPart[] | undefined,
  chat: ChatState | undefined,
  enabled: boolean,
  inSubAgent = false,
) {
  const density = useTranscriptDetail();
  const [query, setQuery] = useState<string | null>(null);
  const [chosen, setChosen] = useState<ChatSearchMatch>();
  const [ticketResultText, setTicketResultText] = useState(
    () => new Map<string, string>(),
  );
  const indexTicketResult = useCallback((anchor: string, text: string) => {
    setTicketResultText((current) => new Map(current).set(anchor, text));
    return () => {
      setTicketResultText((current) => {
        if (current.get(anchor) !== text) return current;
        const remaining = new Map(current);
        remaining.delete(anchor);
        return remaining;
      });
    };
  }, []);
  const input = useRef<HTMLInputElement>(null);
  const returnFocus = useRef<HTMLElement | null>(null);
  // Returning from a file preview leaves focus to that layer's opener.
  const pendingFocus = useRef(false);
  const matches = useMemo(
    () =>
      query && chat && parts
        ? findChatMatches(parts, query, chat.links, chat.harness.name, {
            density,
            inSubAgent,
            ticketResultText,
          })
        : [],
    [parts, query, chat, density, inSubAgent, ticketResultText],
  );
  const index = Math.max(
    0,
    matches.findIndex(
      (match) =>
        match.anchor === chosen?.anchor &&
        match.occurrence === chosen.occurrence,
    ),
  );
  const search = useMemo(
    () =>
      query === null
        ? null
        : {
            query,
            active: matches[index],
            indexTicketResult,
          },
    [index, indexTicketResult, matches, query],
  );
  const open = () => {
    if (query === null) {
      pendingFocus.current = true;
      returnFocus.current =
        document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
      setQuery("");
    } else {
      input.current?.focus({ preventScroll: true });
      input.current?.select();
    }
  };
  const close = (fallback: HTMLElement | null) => {
    pendingFocus.current = false;
    setQuery(null);
    setChosen(undefined);
    const target = returnFocus.current;
    const focus =
      target?.isConnected &&
      target !== document.body &&
      !target.closest("[hidden], [inert]")
        ? target
        : fallback;
    focus?.focus({ preventScroll: true });
  };
  const opened = query !== null;
  useLayoutEffect(() => {
    if (!enabled || !opened || !pendingFocus.current) return;
    pendingFocus.current = false;
    input.current?.focus({ preventScroll: true });
  }, [enabled, opened]);
  return {
    search,
    input,
    index,
    count: matches.length,
    open,
    close,
    write(value: string) {
      setQuery(value);
      setChosen(undefined);
    },
    move(by: -1 | 1) {
      setChosen(matches[moveMatch(index, by, matches.length)]);
    },
  };
}

function highlight(name: string, ranges: Range[]) {
  const store = globalThis.CSS?.highlights;
  if (!store || typeof Highlight === "undefined" || !ranges.length) return;
  const group = store.get(name) ?? new Highlight();
  for (const range of ranges) group.add(range);
  store.set(name, group);
  return () => {
    for (const range of ranges) group.delete(range);
    if (!group.size) store.delete(name);
  };
}

/** Only the selected match opens folds. All visible matches keep their native text marks. */
export function useChatSearchMarks(
  root: RefObject<HTMLElement | null>,
  parts: readonly TranscriptPart[],
  jump: ((element: HTMLElement, rect?: DOMRect) => void) | undefined,
) {
  const search = useContext(ChatSearchContext);
  const selected = search?.active;
  const query = search?.query ?? "";
  const jumped = useRef<
    { query: string; element: HTMLElement; occurrence: number } | undefined
  >(undefined);
  const jumpTo = useEffectEvent((element: HTMLElement, rect?: DOMRect) =>
    jump?.(element, rect),
  );
  useLayoutEffect(() => {
    const content = root.current;
    if (!content || !selected || !query.trim()) {
      jumped.current = undefined;
      return;
    }
    const mark = () => {
      const all: Range[] = [];
      let activeRange: Range | undefined;
      let target: HTMLElement | undefined;
      for (const label of content.querySelectorAll<HTMLElement>(
        "[data-chat-search]",
      )) {
        const ranges = chatMatchRanges(label, query);
        all.push(...ranges);
        if (label.dataset.chatSearch === selected.anchor) {
          target = label;
          activeRange = ranges[selected.occurrence];
        }
      }
      const removeOther = highlight("chat-search-match", all);
      const removeActive = highlight(
        "chat-search-current",
        activeRange ? [activeRange] : [],
      );
      if (target && !removeActive) target.dataset.chatActiveMatch = "";
      if (
        target &&
        (jumped.current?.query !== query ||
          jumped.current.element !== target ||
          jumped.current.occurrence !== selected.occurrence)
      ) {
        jumped.current = {
          element: target,
          query,
          occurrence: selected.occurrence,
        };
        jumpTo(target, activeRange?.getBoundingClientRect?.());
      }
      return () => {
        removeOther?.();
        removeActive?.();
        if (target) delete target.dataset.chatActiveMatch;
      };
    };
    let removeMarks = mark();
    if (!selected.anchor.startsWith(STEP_TOOL_SEARCH_PREFIX))
      return removeMarks;

    // The selected detail can be closed and remounted by its own disclosure.
    const stepAnchor = selected.anchor.slice(STEP_TOOL_SEARCH_PREFIX.length);
    const disclosure = Array.from(
      content.querySelectorAll<HTMLElement>("[data-step-row][aria-expanded]"),
    ).find((button) => button.dataset.chatSearch === stepAnchor);
    if (!disclosure) return removeMarks;
    const observer = new MutationObserver(() => {
      removeMarks();
      removeMarks = mark();
    });
    observer.observe(disclosure, {
      attributes: true,
      attributeFilter: ["aria-expanded"],
    });
    return () => {
      observer.disconnect();
      removeMarks();
    };
  }, [parts, query, root, selected]);
  return selected;
}
