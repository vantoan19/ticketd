import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { attachQuietScroll } from "@/features/tickets/detail-scroll";
import { useSteady } from "@/lib/steady";

/** Within this many pixels of the end counts as being at the bottom. */
const BOTTOM = 8;

/** Where a Chat was left this session: following, or at a scroll offset. */
const positions = new Map<string, number | "end">();

/**
 * What rows ask of the reading position: whether the reader follows the end, and
 * to keep a row in place when the reader opens or closes it.
 */
export type Reading = {
  follows: () => boolean;
  keep: (element: Element) => void;
  jump?: (element: HTMLElement, rect?: DOMRect) => void;
};
export const ReadingContext = createContext<Reading>({
  follows: () => true,
  keep: () => {},
});
export const useReading = () => useContext(ReadingContext);

type Anchor = { element: Element; offset: number; key: string } | null;

/** A grouped row can gain earlier members when the history window expands. */
export function anchorGroup(kind: string, ids: readonly string[]) {
  const keys = ids.map((id) => `${kind}:${encodeURIComponent(id)}`);
  return {
    "data-anchor": keys.at(-1) ?? "",
    "data-anchor-members": keys.length > 1 ? keys.join(" ") : undefined,
  };
}

const atBottom = (box: HTMLElement) =>
  box.scrollHeight - box.scrollTop - box.clientHeight <= BOTTOM;

/**
 * Finds the first direct child of `column` whose bottom edge extends below
 * `top`, using binary search over the stacked, non-overlapping children.
 * Returns `-1` when a probed child reports an unlaid-out zero rect (e.g.
 * `display: none`/`contents` wrappers or partial jsdom mocks) so callers fall
 * back to the full `[data-anchor]` scan.
 */
function firstVisibleChild(children: HTMLCollection, top: number): number {
  let lo = 0;
  let hi = children.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    const rect = children[mid]!.getBoundingClientRect();
    if (rect.height === 0 && rect.top === 0 && rect.bottom === 0) return -1;
    if (rect.bottom > top) hi = mid;
    else lo = mid + 1;
  }
  return lo;
}

/**
 * Notes the innermost first visible `[data-anchor]` inside `box`. When
 * `column` has stacked direct children, binary-searches to the first visible
 * child before scanning its `[data-anchor]` subtree.
 */
function captureAnchor(
  box: HTMLElement,
  column: HTMLDivElement | null,
  anchor: { current: Anchor },
  boxTop?: number,
) {
  const top = boxTop ?? box.getBoundingClientRect().top;
  const state: { chosen: Anchor | null } = { chosen: null };
  const visit = (element: HTMLElement) => {
    // Anchors come in document order: past the chosen one's subtree, stop.
    if (state.chosen && !state.chosen.element.contains(element)) return false;
    const rect = element.getBoundingClientRect();
    if (rect.bottom > top)
      state.chosen = {
        element,
        offset: rect.top - top,
        key: element.dataset.anchor ?? "",
      };
    return true;
  };
  if (column && box.contains(column) && column.children.length > 0) {
    const children = column.children;
    const start = firstVisibleChild(children, top);
    if (start >= 0 && start < children.length) {
      for (let index = start; index < children.length; index += 1) {
        const child = children[index];
        if (!(child instanceof HTMLElement)) continue;
        if (state.chosen && !state.chosen.element.contains(child)) break;
        if (child.hasAttribute("data-anchor") && !visit(child)) break;
        for (const descendant of child.querySelectorAll<HTMLElement>(
          "[data-anchor]",
        )) {
          if (!visit(descendant)) {
            anchor.current = state.chosen;
            return;
          }
        }
        if (state.chosen) break;
      }
      if (state.chosen) {
        anchor.current = state.chosen;
        return;
      }
    }
  }
  for (const element of box.querySelectorAll<HTMLElement>("[data-anchor]")) {
    if (!visit(element)) break;
  }
  anchor.current = state.chosen;
}

/**
 * Returns the last `[data-seen]` item whose top is above `bottom`. Checks from
 * the tail in O(1) while following the end, and binary-searches in O(log N)
 * otherwise (falling back to a linear scan on unlaid-out zero rects).
 */
function findLastSeen(
  box: HTMLElement,
  bottom: number,
  isFollowing: boolean,
): string | undefined {
  const seen = box.querySelectorAll<HTMLElement>("[data-seen]");
  const count = seen.length;
  if (count === 0) return undefined;
  if (isFollowing) {
    const tail = seen[count - 1]!;
    const rect = tail.getBoundingClientRect();
    if (
      !(rect.height === 0 && rect.top === 0 && rect.bottom === 0) &&
      rect.top < bottom
    )
      return tail.dataset.seen;
  }
  let lo = 0;
  let hi = count;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    const rect = seen[mid]!.getBoundingClientRect();
    if (rect.height === 0 && rect.top === 0 && rect.bottom === 0) {
      let last: string | undefined;
      for (let i = 0; i < count; i += 1) {
        if (seen[i]!.getBoundingClientRect().top < bottom)
          last = seen[i]!.dataset.seen;
      }
      return last;
    }
    if (rect.top < bottom) lo = mid + 1;
    else hi = mid;
  }
  return lo > 0 ? seen[lo - 1]!.dataset.seen : undefined;
}

/**
 * Notes the innermost first visible `[data-anchor]` when not following, and
 * returns the last `[data-seen]` item in view when the window has focus. An
 * anchor with a value is found again if its row is remounted. A grouped row
 * can also match one of its previous members if the grouping changed.
 */
function note(
  box: HTMLElement,
  column: HTMLDivElement | null,
  anchor: { current: Anchor },
  isFollowing: boolean,
) {
  if (isFollowing) {
    if (!document.hasFocus()) return undefined;
    const bottom = box.getBoundingClientRect().top + box.clientHeight;
    return findLastSeen(box, bottom, true);
  }
  const top = box.getBoundingClientRect().top;
  captureAnchor(box, column, anchor, top);
  if (!document.hasFocus()) return undefined;
  return findLastSeen(box, top + box.clientHeight, false);
}

/** The anchor's element, or the row that replaced it under the same key. */
function anchored(box: HTMLElement, anchor: NonNullable<Anchor>) {
  if (anchor.element.isConnected) return anchor.element;
  if (!anchor.key) return null;
  for (const element of box.querySelectorAll<HTMLElement>("[data-anchor]"))
    if (
      element.dataset.anchor === anchor.key ||
      element.dataset.anchorMembers?.split(" ").includes(anchor.key)
    )
      return element;
  return null;
}

function restoreAnchor(box: HTMLElement, anchor: NonNullable<Anchor>) {
  const element = anchored(box, anchor);
  if (!element) return true;
  const offset =
    element.getBoundingClientRect().top - box.getBoundingClientRect().top;
  const moved = offset - anchor.offset;
  const target = box.scrollTop + moved;
  // WebKit can lay out a rebuilt row before the scroller accounts for a
  // content-visibility turn's height. Wait for its resize before reading again.
  if (target >= 1 && box.scrollHeight <= box.clientHeight) return false;
  if (moved) box.scrollTop = target;
  return true;
}

/** Keeps where the Chat is now, for when it reopens this session. */
const remember = (chatId: string, following: boolean, box: HTMLElement) =>
  positions.set(chatId, following ? "end" : box.scrollTop);

/** How long after the reader's wheel, touch or key a scroll counts as theirs. */
const INPUT_MS = 500;

/**
 * Holds the reading position of the transcript: `root` goes on the scrolling
 * element, `content` on the column inside it, `marker` on the New marker.
 * Following is an intent: it stops only when the reader scrolls up (wheel, touch,
 * keys or the scrollbar) and resumes at the bottom, from `follow()` (Jump to
 * latest, sending, answering), or with End. A smaller offset alone is not the
 * reader: content that shrinks (a dock card leaving, a turn folding) clamps the
 * offset, and its scroll event lands a frame later, often after more content
 * arrived, so it reads as "up and not at the bottom".
 * Both the content and the scroller are watched, so a dock or composer that grows
 * keeps the end in view too. Otherwise
 * the first visible `[data-anchor]` keeps its offset through every change, since
 * WebKit has no CSS scroll anchoring.
 *
 * The position is kept as it changes, so reopening the Chat this session
 * restores it (a scroller read on the way out is already detached).
 *
 * On open it goes to the New marker a quarter down when what is new does not fit,
 * else to the bottom; with nothing new, to where the Chat was left this session.
 * `onRead` is told the last item in view in a focused window as it changes; the
 * host keeps it with the Chat (#365) and it only moves forward there.
 */
export function useTranscriptScroll(
  chatId: string,
  {
    onRead = () => {},
    historyStart,
  }: { onRead?: (itemId: string) => void; historyStart?: number | null } = {},
) {
  const root = useRef<HTMLDivElement>(null);
  // The fresh-session picker replaces the column while keeping the scroller.
  const [column, setColumn] = useState<HTMLDivElement | null>(null);
  const columnRef = useRef<HTMLDivElement | null>(null);
  const setContent = useCallback((element: HTMLDivElement | null) => {
    columnRef.current = element;
    setColumn(element);
  }, []);
  const marker = useRef<HTMLDivElement>(null);
  const [following, setFollowing] = useState(true);
  const follows = useRef(true);
  const anchor = useRef<Anchor>(null);
  const awaitingHistoryLayout = useRef(false);
  // The offset after the last scroll, ours or the reader's.
  const lastTop = useRef(0);
  // The scroller's height at the last scroll or resize: a taller one (the Jump
  // strip closing at the end) clamps the offset, which is not the reader.
  const lastHeight = useRef(0);
  const opened = useRef("");
  // When the reader last used the wheel, touch or keys here, or holds the
  // pointer down (dragging the scrollbar or a selection).
  const input = useRef(-Infinity);
  const pressed = useRef(false);
  const theirs = () =>
    pressed.current || performance.now() - input.current < INPUT_MS;
  const setFollows = (next: boolean) => {
    if (next === follows.current) return;
    follows.current = next;
    if (next) anchor.current = null;
    setFollowing(next);
  };
  const told = useRef<string | undefined>(undefined);
  // The latest `onRead`, for scroll and resize callbacks that outlive a render.
  const onReadRef = useRef(onRead);
  useLayoutEffect(() => {
    onReadRef.current = onRead;
  });
  const read = (box: HTMLElement) => {
    const last = note(box, columnRef.current, anchor, follows.current);
    if (last && last !== told.current) {
      told.current = last;
      onReadRef.current(last);
    }
  };

  // The opening position, before the first paint. The marker is placed once and
  // stays until the reader sends or leaves, so this runs only when the Chat opens.
  useLayoutEffect(() => {
    const box = root.current;
    if (!box || opened.current === chatId) return;
    opened.current = chatId;
    awaitingHistoryLayout.current = false;
    const saved = positions.get(chatId);
    const line = marker.current;
    if (line) {
      const lineTop =
        line.getBoundingClientRect().top -
        box.getBoundingClientRect().top +
        box.scrollTop;
      if (box.scrollHeight - lineTop > box.clientHeight)
        box.scrollTop = lineTop - box.clientHeight / 4;
      else box.scrollTop = box.scrollHeight;
    } else if (typeof saved === "number") box.scrollTop = saved;
    else box.scrollTop = box.scrollHeight;
    follows.current = atBottom(box);
    lastTop.current = box.scrollTop;
    lastHeight.current = box.clientHeight;
    remember(chatId, follows.current, box);
    read(box);
    // The opening position decides whether the control shows from the first paint.
    setFollowing(follows.current);
  }, [chatId]);

  // The earlier page is in the DOM now. Restore the anchor before a scroll
  // event can replace it, including when WebKit delays resize delivery.
  useLayoutEffect(() => {
    const box = root.current;
    if (!box || historyStart == null || follows.current || !anchor.current)
      return;
    awaitingHistoryLayout.current = !restoreAnchor(box, anchor.current);
    lastTop.current = box.scrollTop;
    if (!awaitingHistoryLayout.current) remember(chatId, follows.current, box);
  }, [chatId, historyStart]);

  // The reader's own scrolling: the wheel up leaves at once, even inside the
  // bottom band; touch, keys and a held pointer mark the next scroll as theirs.
  useEffect(() => {
    const box = root.current;
    if (!box) return;
    const detachQuietScroll = attachQuietScroll(box);
    const mark = () => {
      input.current = performance.now();
      awaitingHistoryLayout.current = false;
    };
    const wheel = (event: WheelEvent) => {
      mark();
      if (event.deltaY < 0 && box.scrollTop > 0 && follows.current) {
        follows.current = false;
        setFollowing(false);
        positions.set(chatId, box.scrollTop);
        captureAnchor(box, columnRef.current, anchor);
      }
    };
    const press = () => {
      pressed.current = true;
      awaitingHistoryLayout.current = false;
    };
    const release = () => {
      if (!pressed.current) return;
      pressed.current = false;
      mark();
    };
    box.addEventListener("wheel", wheel, { passive: true });
    box.addEventListener("touchmove", mark, { passive: true });
    box.addEventListener("keydown", mark);
    box.addEventListener("pointerdown", press);
    window.addEventListener("pointerup", release);
    window.addEventListener("pointercancel", release);
    return () => {
      detachQuietScroll();
      box.removeEventListener("wheel", wheel);
      box.removeEventListener("touchmove", mark);
      box.removeEventListener("keydown", mark);
      box.removeEventListener("pointerdown", press);
      window.removeEventListener("pointerup", release);
      window.removeEventListener("pointercancel", release);
    };
  }, [chatId]);

  // Every change to the content, or to the scroller's own height, keeps the
  // bottom, or the anchor, where it was.
  useEffect(() => {
    const box = root.current;
    if (!box || !column || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (follows.current) {
        box.scrollTop = box.scrollHeight;
        lastTop.current = box.scrollTop;
      } else if (anchor.current) {
        const restored = restoreAnchor(box, anchor.current);
        if (restored) awaitingHistoryLayout.current = false;
        lastTop.current = box.scrollTop;
      }
      // The scroller's new height is seen here, whether or not a scroll event
      // follows: a resize that moves nothing must not make a later scroll up
      // read as a clamp. Its offset is the new baseline too.
      if (box.clientHeight !== lastHeight.current) {
        lastHeight.current = box.clientHeight;
        lastTop.current = box.scrollTop;
      }
      if (!awaitingHistoryLayout.current) {
        remember(chatId, follows.current, box);
        read(box);
      }
    });
    observer.observe(column);
    observer.observe(box);
    return () => observer.disconnect();
  }, [chatId, column]);

  const onScroll = () => {
    const box = root.current;
    if (!box || awaitingHistoryLayout.current) return;
    const top = box.scrollTop;
    const grew = box.clientHeight > lastHeight.current;
    lastHeight.current = box.clientHeight;
    const up = top < lastTop.current - 1 && !grew;
    lastTop.current = top;
    // Following stops only when the reader moves up; it resumes at the bottom.
    if (follows.current) {
      if (up && theirs()) setFollows(false);
    } else if (!up && atBottom(box)) setFollows(true);
    if (follows.current && !atBottom(box)) {
      box.scrollTop = box.scrollHeight;
      lastTop.current = box.scrollTop;
    }
    remember(chatId, follows.current, box);
    read(box);
  };

  const follow = () => {
    const box = root.current;
    awaitingHistoryLayout.current = false;
    setFollows(true);
    if (box) {
      box.scrollTop = box.scrollHeight;
      lastTop.current = box.scrollTop;
      remember(chatId, follows.current, box);
    }
  };

  /** Search and the Turn Outline can move the reader away from the live edge. */
  const jump = useSteady((element: HTMLElement, rect?: DOMRect) => {
    const box = root.current;
    if (!box?.contains(element)) return;
    awaitingHistoryLayout.current = false;
    const target = rect?.height ? rect : element.getBoundingClientRect();
    box.scrollTop +=
      target.top - box.getBoundingClientRect().top - box.clientHeight / 4;
    lastTop.current = box.scrollTop;
    const atLiveEdge = atBottom(box);
    setFollows(atLiveEdge);
    remember(chatId, atLiveEdge, box);
    read(box);
  });

  /**
   * The reader opened or closed `element`: while they read further up it stays
   * where it is, so what they clicked does not move away from them. At the
   * bottom the transcript keeps following; only scrolling up stops that.
   */
  const keep = useSteady((element: Element) => {
    const box = root.current;
    if (!box || follows.current) return;
    const offset =
      element.getBoundingClientRect().top - box.getBoundingClientRect().top;
    anchor.current = {
      element,
      offset,
      key: element.getAttribute("data-anchor") ?? "",
    };
  });
  // Every row reads this: one value for good, so a change to the Chat redraws only its own rows.
  const reading = useMemo<Reading>(
    () => ({ follows: () => follows.current, keep, jump }),
    [keep, jump],
  );

  return {
    root,
    content: setContent,
    marker,
    following,
    reading,
    follow,
    onScroll,
  };
}
