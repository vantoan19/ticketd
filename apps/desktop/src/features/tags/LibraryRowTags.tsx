import {
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import {
  tagVocabularyForCollection,
  type TagCollection,
} from "@/lib/api/ticket-tag-groups";
import { skip, ticketTagVocabularyRead, useRead } from "@/lib/workspace-reads";
import { MoreTags, observeTagLine } from "@/features/tickets/RowTags";
import { TicketTagPill } from "@/features/tickets/TicketTagPill";
import {
  ticketTagDisplay,
  type TicketTagDisplay,
} from "@/features/tickets/ticket-tag-display";
import "./library-row-tags.css";

/** Index the Workspace vocabulary once for the library or reader using it. */
export function useLibraryTagDisplay(
  collection: TagCollection,
  enabled = true,
) {
  const { value } = useRead(ticketTagVocabularyRead, enabled ? null : skip);
  return useMemo(
    () => ticketTagDisplay(tagVocabularyForCollection(value, collection)),
    [collection, value],
  );
}

function fittingTags(
  tags: readonly TicketTagDisplay[],
  widths: number[],
  room: number,
  countWidth: number,
) {
  const gap = 4;
  const limit = 3;
  const sizes = widths.map((width) => width + gap);
  const all = sizes.reduce((total, width) => total + width, -gap);
  const budget =
    all <= room && sizes.length <= limit ? room + gap : room - countWidth;
  const first = sizes[0] ?? Infinity;
  const firstFits = first <= budget;
  const remaining = budget - (firstFits ? first : 0);
  const named =
    !firstFits || tags[0]?.icon
      ? tags.findIndex(
          (tag, index) => !tag.icon && (sizes[index] ?? Infinity) <= remaining,
        )
      : -1;
  // First tag, then one readable name, then any other tags that fit. Render
  // them back in workspace order so a resize never reorders the row.
  const candidates = new Set([0, named, ...tags.keys()]);
  const visible: number[] = [];
  let used = 0;
  for (const index of candidates) {
    const width = sizes[index];
    if (width === undefined || used + width > budget) continue;
    visible.push(index);
    if (visible.length === limit) break;
    used += width;
  }
  return visible;
}

export function LibraryRowTags({
  tags,
  sectionTag,
  onTagClick,
  tagActionLabel,
}: {
  tags: readonly TicketTagDisplay[];
  sectionTag?: string;
  onTagClick?: (name: string) => void;
  tagActionLabel?: (name: string) => string;
}) {
  const shownTags = useMemo(
    () => tags.filter((tag) => tag.name !== sectionTag),
    [tags, sectionTag],
  );
  const lane = useRef<HTMLSpanElement>(null);
  const samples = useRef<HTMLSpanElement>(null);
  const sampleCount = useRef<HTMLSpanElement>(null);
  const [visible, setVisible] = useState<readonly number[]>([]);
  const restoreFocus = useRef(false);
  useLayoutEffect(() => {
    const box = lane.current;
    const labels = samples.current;
    const count = sampleCount.current;
    if (!box || !labels || !count) return;
    const refit = () => {
      const widths = Array.from(
        labels.children,
        (sample) => sample.getBoundingClientRect().width,
      );
      const room = box.getBoundingClientRect().width + 0.5;
      const countWidth = count.getBoundingClientRect().width;
      // The navigator can be mounted before it has layout, for example in an
      // inactive pane. Give it an initial preview until it has a measured width.
      const next =
        room <= 0.5 || widths.some((width) => width === 0)
          ? fittingTags(shownTags, widths, Infinity, 0)
          : fittingTags(shownTags, widths, room, countWidth);
      const focused = document.activeElement?.closest<HTMLElement>(
        "[data-library-tag-index]",
      );
      if (focused && box.contains(focused)) {
        const index = Number(focused.dataset.libraryTagIndex);
        restoreFocus.current = !next.includes(index);
      }
      setVisible((previous) =>
        previous.length === next.length &&
        previous.every((index, position) => index === next[position])
          ? previous
          : next,
      );
    };
    refit();
    if (typeof ResizeObserver === "undefined") return;
    const releaseBox = observeTagLine(box, refit);
    const releaseSamples = observeTagLine(labels, refit);
    return () => {
      releaseBox();
      releaseSamples();
    };
  }, [shownTags]);
  useLayoutEffect(() => {
    if (!restoreFocus.current) return;
    restoreFocus.current = false;
    const box = lane.current;
    (
      box?.querySelector<HTMLElement>("button.ticket-more-tags") ??
      box
        ?.closest("[data-library-tag-row]")
        ?.querySelector<HTMLElement>("[data-library-row-start]")
    )?.focus({ preventScroll: true });
  }, [visible]);
  if (shownTags.length === 0) return null;
  const hidden = shownTags.filter((_, index) => !visible.includes(index));
  return (
    <span className="library-row-tags" ref={lane} data-library-tag-preview>
      <span className="library-tag-samples" aria-hidden ref={samples}>
        {shownTags.map((tag) => (
          <TicketTagPill
            key={tag.name}
            tag={tag}
            size="library"
            iconSurface="navigator"
            disclosure="none"
            measure
          />
        ))}
      </span>
      <span
        className="library-tag-count-sample ticket-more-tags"
        aria-hidden
        ref={sampleCount}
      >
        +{shownTags.length}
      </span>
      <span className="library-tag-visible">
        {shownTags.map(
          (tag, index) =>
            visible.includes(index) && (
              <span key={tag.name} data-library-tag-index={index}>
                <TicketTagPill
                  tag={tag}
                  size="library"
                  iconSurface="navigator"
                  disclosure="focus"
                  keyboard={false}
                  {...(!tag.icon &&
                    onTagClick && {
                      onActivate: {
                        label: tagActionLabel?.(tag.name) ?? tag.name,
                        run: () => onTagClick(tag.name),
                      },
                    })}
                />
              </span>
            ),
        )}
        {hidden.length > 0 && (
          <MoreTags tags={hidden} keyboard={false} library />
        )}
      </span>
    </span>
  );
}

/** Let an accessory or a layer opened from it handle Escape before the library. */
export function isLibraryRowTagEscape(target: EventTarget | null) {
  return (
    target instanceof HTMLElement &&
    !!(
      target.closest("[data-library-row-time], [data-library-tag-preview]") ||
      target.ownerDocument.querySelector("[data-library-tag-overflow]")
    )
  );
}

/** One Tab stop on the row; Left and Right visit its secondary controls. */
export function handleLibraryRowTagNavigation(
  event: KeyboardEvent<HTMLElement>,
) {
  if (
    event.defaultPrevented ||
    event.altKey ||
    event.ctrlKey ||
    event.metaKey ||
    event.shiftKey
  )
    return;
  if (
    event.key !== "ArrowRight" &&
    event.key !== "ArrowLeft" &&
    event.key !== "Escape"
  )
    return;
  const target = event.target;
  if (!(target instanceof HTMLElement)) return;
  const row = target.closest("[data-library-tag-row]");
  const start = row?.querySelector<HTMLElement>("[data-library-row-start]");
  if (!start || !row) return;
  if (event.key === "Escape") {
    if (target === start || !isLibraryRowTagEscape(target)) return;
    // Radix closes the open tag tooltip without moving off its trigger.
    if (
      target.matches('[data-state$="-open"]') ||
      target.getAttribute("aria-expanded") === "true"
    )
      return;
    start.focus();
  } else {
    const controls = [
      start,
      ...row.querySelectorAll<HTMLElement>(
        "[data-library-row-time], .library-tag-visible :is(button, [tabindex='-1'])",
      ),
    ];
    const index = controls.indexOf(target);
    if (index < 0 || (index === 0 && event.key === "ArrowLeft")) return;
    controls[index + (event.key === "ArrowRight" ? 1 : -1)]?.focus();
  }
  event.preventDefault();
  event.stopPropagation();
}
