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
const DISCLOSURE_PREVIEW = 240;

type SavedAnchor = { offset: number; key: string };
type Anchor = (SavedAnchor & { element?: Element }) | null;

/** A row survives layout changes across reopen. An offset covers unkeyed rows. */
const positions = new Map<
  string,
  { top: number; anchor?: SavedAnchor } | "end"
>();

/**
 * What rows ask of the reading position: whether the reader follows the end, and
 * to keep a row in place when the reader opens or closes it.
 */
export type Reading = {
  follows: () => boolean;
  keep: (element: Element, openedId?: string) => void;
  jump?: (element: HTMLElement, rect?: DOMRect) => void;
};
export const ReadingContext = createContext<Reading>({
  follows: () => true,
  keep: () => {},
});
export const useReading = () => useContext(ReadingContext);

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

const readingAnchor = (box: HTMLElement, element: Element) => ({
  element,
  offset: element.getBoundingClientRect().top - box.getBoundingClientRect().top,
  key: element.getAttribute("data-anchor") ?? "",
});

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
  const state: { chosen: Anchor } = { chosen: null };
  const visit = (element: HTMLElement) => {
    // Anchors come in document order: past the chosen one's subtree, stop.
    if (state.chosen?.element && !state.chosen.element.contains(element))
      return false;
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
        if (state.chosen?.element && !state.chosen.element.contains(child))
          break;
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
      for (const element of seen) {
        const rect = element.getBoundingClientRect();
        if (
          (rect.height !== 0 || rect.top !== 0 || rect.bottom !== 0) &&
          rect.top < bottom
        )
          last = element.dataset.seen;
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
  keepAnchor: boolean,
) {
  if (isFollowing) {
    if (!document.hasFocus()) return undefined;
    const bottom = box.getBoundingClientRect().top + box.clientHeight;
    return findLastSeen(box, bottom, true);
  }
  const top = box.getBoundingClientRect().top;
  if (!keepAnchor) {
    captureAnchor(box, column, anchor, top);
  }
  if (!document.hasFocus()) return undefined;
  return findLastSeen(box, top + box.clientHeight, false);
}

/** The anchor's element, or the row that replaced it under the same key. */
function anchored(box: HTMLElement, anchor: NonNullable<Anchor>) {
  if (anchor.element?.isConnected) return anchor.element;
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

function jumpStripInMotion(box: HTMLElement) {
  return box.parentElement
    ?.querySelector(".chat-jump")
    ?.getAnimations?.()
    .some((animation) => animation.playState === "running");
}

function revealDisclosure(
  box: HTMLElement,
  trigger: Element,
  detail: HTMLElement,
) {
  const rect = detail.getBoundingClientRect();
  const bottom = box.getBoundingClientRect().top + box.clientHeight;
  const triggerTop = trigger.getBoundingClientRect().top;
  const room = box.clientHeight - Math.max(0, rect.top - triggerTop);
  const reveal = Math.min(rect.height, DISCLOSURE_PREVIEW, Math.max(0, room));
  const needed = Math.max(0, rect.top + reveal - bottom);
  if (needed) box.scrollTop += needed;
  return needed > 0;
}

function revealFocusedDisclosure(
  box: HTMLElement,
  focused: Element,
  trigger: Element,
  detail: HTMLElement,
) {
  const top = box.getBoundingClientRect().top + box.clientTop;
  const height = box.clientHeight;
  const bottom = top + height;
  const focus = focused.getBoundingClientRect();
  if (focus.top >= top && focus.bottom <= bottom) return false;
  if (focus.height > height && focus.top < bottom && focus.bottom > top)
    return false;

  const body = detail.getBoundingClientRect();
  const cardTop = Math.min(
    trigger.getBoundingClientRect().top,
    body.top,
    focus.top,
  );
  const cardBottom = Math.max(body.bottom, focus.bottom);
  const cardFits = cardBottom - cardTop <= height;
  const targetTop = cardFits ? cardTop : focus.top;
  const targetBottom = cardFits
    ? cardBottom
    : Math.min(focus.bottom, focus.top + height);
  const offset = box.scrollTop;
  box.scrollTop += targetTop < top ? targetTop - top : targetBottom - bottom;
  return box.scrollTop !== offset;
}

/** Keeps where the Chat is now, for when it reopens this session. */
function remember(
  chatId: string,
  following: boolean,
  box: HTMLElement,
  anchor?: Anchor,
) {
  const saved = anchor?.key
    ? { key: anchor.key, offset: anchor.offset }
    : undefined;
  positions.set(
    chatId,
    following ? "end" : { top: box.scrollTop, ...(saved && { anchor: saved }) },
  );
}

/** How long after the reader's wheel, touch or key a scroll counts as theirs. */
const INPUT_MS = 500;

/**
 * Holds the reading position of the transcript: `root` goes on the scrolling
 * element, `content` on the column inside it, `marker` on the New marker.
 * Following is an intent: opening a disclosure or scrolling up pauses it. It
 * resumes when the reader scrolls back to the bottom or from `follow()` (Jump to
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
    openingReady = true,
  }: {
    onRead?: (itemId: string) => void;
    historyStart?: number | null;
    openingReady?: boolean;
  } = {},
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
  const heldDisclosure = useRef<{
    trigger: Element;
    bodyId: string;
    focusing: boolean;
  } | null>(null);
  const disclosure = useRef<{
    id: string;
    trigger: Element;
    height: number;
    heightBeforeJumpStrip: number | undefined;
  } | null>(null);
  const awaitingAnchorLayout = useRef(false);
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
  const read = (box: HTMLElement, revealed = false) => {
    const element = heldDisclosure.current
      ? anchor.current?.element
      : undefined;
    if (!element?.isConnected) heldDisclosure.current = null;
    if (revealed && element?.isConnected) {
      anchor.current = readingAnchor(box, element);
    }
    const last = note(
      box,
      columnRef.current,
      anchor,
      follows.current,
      heldDisclosure.current !== null,
    );
    if (last && last !== told.current) {
      told.current = last;
      onReadRef.current(last);
    }
  };

  // The opening position, before the first paint. The marker is placed once and
  // stays until the reader leaves, so this runs only when the Chat opens.
  useLayoutEffect(() => {
    const box = root.current;
    if (!box || !openingReady || opened.current === chatId) return;
    opened.current = chatId;
    awaitingAnchorLayout.current = false;
    disclosure.current = null;
    const saved = positions.get(chatId);
    const line = marker.current;
    anchor.current = null;
    heldDisclosure.current = null;
    if (line) {
      const lineTop =
        line.getBoundingClientRect().top -
        box.getBoundingClientRect().top +
        box.scrollTop;
      if (box.scrollHeight - lineTop > box.clientHeight)
        box.scrollTop = lineTop - box.clientHeight / 4;
      else box.scrollTop = box.scrollHeight;
    } else if (saved && saved !== "end") {
      box.scrollTop = saved.top;
      if (saved.anchor) {
        anchor.current = saved.anchor;
        // A remounted turn can still change height after this first layout.
        // Keep the saved offset through the resize and its queued scroll event.
        awaitingAnchorLayout.current = true;
        restoreAnchor(box, saved.anchor);
      }
    } else box.scrollTop = box.scrollHeight;
    follows.current =
      (line !== null || !saved || saved === "end") && atBottom(box);
    lastTop.current = box.scrollTop;
    lastHeight.current = box.clientHeight;
    if (!awaitingAnchorLayout.current) {
      read(box);
      remember(chatId, follows.current, box, anchor.current);
    }
    // The opening position decides whether the control shows from the first paint.
    setFollowing(follows.current);
  }, [chatId, openingReady]);

  // The earlier page is in the DOM now. Restore the anchor before a scroll
  // event can replace it, including when WebKit delays resize delivery.
  useLayoutEffect(() => {
    const box = root.current;
    if (
      !box ||
      historyStart == null ||
      follows.current ||
      !anchor.current ||
      awaitingAnchorLayout.current
    )
      return;
    awaitingAnchorLayout.current = !restoreAnchor(box, anchor.current);
    lastTop.current = box.scrollTop;
    if (!awaitingAnchorLayout.current)
      remember(chatId, follows.current, box, anchor.current);
  }, [chatId, historyStart]);

  // The reader's own scrolling: the wheel up leaves at once, even inside the
  // bottom band; touch, keys and a held pointer mark the next scroll as theirs.
  useEffect(() => {
    const box = root.current;
    if (!box) return;
    const detachQuietScroll = attachQuietScroll(box);
    const mark = () => {
      input.current = performance.now();
      awaitingAnchorLayout.current = false;
      disclosure.current = null;
    };
    const wheel = (event: WheelEvent) => {
      mark();
      if (event.deltaY < 0 && box.scrollTop > 0 && follows.current) {
        follows.current = false;
        setFollowing(false);
        captureAnchor(box, columnRef.current, anchor);
        remember(chatId, false, box, anchor.current);
      }
    };
    const press = () => {
      pressed.current = true;
      awaitingAnchorLayout.current = false;
      disclosure.current = null;
    };
    const release = () => {
      if (!pressed.current) return;
      pressed.current = false;
      mark();
    };
    let focusFrame: number | undefined;
    const focusInspected = ({ target }: FocusEvent) => {
      const held = heldDisclosure.current;
      if (!held || !(target instanceof Element)) return;
      const body = document.getElementById(held.bodyId);
      if (target !== held.trigger && !body?.contains(target)) return;
      const capture = () => {
        anchor.current = readingAnchor(box, target);
        lastTop.current = box.scrollTop;
        remember(chatId, false, box, anchor.current);
      };
      // Native focus can scroll the body into view after focusin has fired.
      capture();
      held.focusing = true;
      if (focusFrame !== undefined) cancelAnimationFrame(focusFrame);
      focusFrame = requestAnimationFrame(() => {
        focusFrame = undefined;
        if (heldDisclosure.current !== held) return;
        held.focusing = false;
        if (document.activeElement === target) capture();
      });
    };
    box.addEventListener("focusin", focusInspected);
    box.addEventListener("wheel", wheel, { passive: true });
    box.addEventListener("touchmove", mark, { passive: true });
    box.addEventListener("keydown", mark);
    box.addEventListener("pointerdown", press);
    window.addEventListener("pointerup", release);
    window.addEventListener("pointercancel", release);
    return () => {
      detachQuietScroll();
      if (focusFrame !== undefined) cancelAnimationFrame(focusFrame);
      box.removeEventListener("focusin", focusInspected);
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
    if (
      !box ||
      !column ||
      !openingReady ||
      typeof ResizeObserver === "undefined"
    )
      return;
    let windowWidth = window.innerWidth;
    let windowHeight = window.innerHeight;
    let revealFrame: number | undefined;
    const cancelRevealFrame = () => {
      if (revealFrame !== undefined) cancelAnimationFrame(revealFrame);
      revealFrame = undefined;
    };
    const observer = new ResizeObserver(() => {
      // Keep the reading offset for dock and content changes. A smaller
      // window can otherwise leave the held keyboard focus outside the pane.
      const windowShrank =
        window.innerWidth < windowWidth || window.innerHeight < windowHeight;
      windowWidth = window.innerWidth;
      windowHeight = window.innerHeight;
      let revealed = false;
      if (follows.current) {
        box.scrollTop = box.scrollHeight;
        lastTop.current = box.scrollTop;
      } else if (anchor.current) {
        const restored = restoreAnchor(box, anchor.current);
        if (restored) awaitingAnchorLayout.current = false;
        const opened = disclosure.current;
        const detail = opened && document.getElementById(opened.id);
        if (opened && detail && box.contains(detail)) {
          const rect = detail.getBoundingClientRect();
          // Loading a diff can append content after the first disclosure resize.
          // Jump to latest takes space throughout its height transition. Later
          // dock changes should preserve the offset without revealing again.
          const jumpStripAppeared =
            opened.heightBeforeJumpStrip !== undefined &&
            box.clientHeight < opened.heightBeforeJumpStrip;
          if (rect.height > opened.height || jumpStripAppeared) {
            revealed = revealDisclosure(box, opened.trigger, detail);
            opened.height = rect.height;
            // A new layout can move the body again before the next paint,
            // even when the scroller and the column keep the same size.
            cancelRevealFrame();
            revealFrame = requestAnimationFrame(() => {
              revealFrame = undefined;
              if (disclosure.current !== opened || !box.contains(detail))
                return;
              if (revealDisclosure(box, opened.trigger, detail)) {
                lastTop.current = box.scrollTop;
                read(box, true);
                remember(chatId, false, box, anchor.current);
              }
              if (jumpStripAppeared && !jumpStripInMotion(box)) {
                opened.heightBeforeJumpStrip = undefined;
              }
              if (
                opened.height >= DISCLOSURE_PREVIEW &&
                opened.heightBeforeJumpStrip === undefined
              ) {
                disclosure.current = null;
              }
            });
          }
        }
        const held = heldDisclosure.current;
        const focused = anchor.current.element;
        if (windowShrank && held && focused === document.activeElement) {
          const body = document.getElementById(held.bodyId);
          if (body && box.contains(body)) {
            revealed =
              revealFocusedDisclosure(box, focused, held.trigger, body) ||
              revealed;
          }
        }
        lastTop.current = box.scrollTop;
      }
      // The scroller's new height is seen here, whether or not a scroll event
      // follows: a resize that moves nothing must not make a later scroll up
      // read as a clamp. Its offset is the new baseline too.
      if (box.clientHeight !== lastHeight.current) {
        lastHeight.current = box.clientHeight;
        lastTop.current = box.scrollTop;
      }
      if (!awaitingAnchorLayout.current) {
        read(box, revealed);
        remember(chatId, follows.current, box, anchor.current);
      }
    });
    observer.observe(column);
    observer.observe(box);
    return () => {
      cancelRevealFrame();
      observer.disconnect();
    };
  }, [chatId, column, openingReady]);

  const onScroll = () => {
    const box = root.current;
    if (!box || opened.current !== chatId || awaitingAnchorLayout.current)
      return;
    const top = box.scrollTop;
    const grew = box.clientHeight > lastHeight.current;
    lastHeight.current = box.clientHeight;
    const up = top < lastTop.current - 1 && !grew;
    const down = top > lastTop.current + 1;
    lastTop.current = top;
    const deliberate = !heldDisclosure.current?.focusing && theirs();
    if ((up || down) && deliberate) heldDisclosure.current = null;
    // Following stops only when the reader moves up; it resumes at the bottom.
    if (follows.current) {
      if (up && deliberate) setFollows(false);
    } else if (down && deliberate && atBottom(box)) setFollows(true);
    if (follows.current && !atBottom(box)) {
      box.scrollTop = box.scrollHeight;
      lastTop.current = box.scrollTop;
    }
    read(box);
    remember(chatId, follows.current, box, anchor.current);
  };

  const follow = () => {
    const box = root.current;
    heldDisclosure.current = null;
    awaitingAnchorLayout.current = false;
    disclosure.current = null;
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
    if (!box?.contains(element) || opened.current !== chatId) return;
    heldDisclosure.current = null;
    awaitingAnchorLayout.current = false;
    disclosure.current = null;
    const target = rect?.height ? rect : element.getBoundingClientRect();
    box.scrollTop +=
      target.top - box.getBoundingClientRect().top - box.clientHeight / 4;
    lastTop.current = box.scrollTop;
    const atLiveEdge = atBottom(box);
    setFollows(atLiveEdge);
    read(box);
    remember(chatId, atLiveEdge, box, anchor.current);
  });

  /**
   * Keep the trigger in place while reading. When it opens, stop following and
   * make enough of its body visible to begin reading without losing the trigger.
   */
  const keep = useSteady((element: Element, openedId?: string) => {
    const box = root.current;
    if (!box?.contains(element)) return;
    disclosure.current = openedId
      ? {
          id: openedId,
          trigger: element,
          height: 0,
          heightBeforeJumpStrip: follows.current ? box.clientHeight : undefined,
        }
      : null;
    if (openedId) {
      // Focus or a closing Jump strip may have already moved the transcript.
      // Its queued scroll event belongs to the position before this inspection.
      lastTop.current = box.scrollTop;
      input.current = -Infinity;
      setFollows(false);
    }
    if (follows.current) return;
    // A settled summary can enter above the disclosure without moving the first visible row.
    // Keep the inspected row until the reader moves the transcript or jumps to another place.
    heldDisclosure.current = openedId
      ? { trigger: element, bodyId: openedId, focusing: false }
      : null;
    anchor.current = readingAnchor(box, element);
    remember(chatId, false, box, anchor.current);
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
