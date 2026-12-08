import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import { ChevronDown, ChevronUp } from "lucide-react";
import { Button } from "@/components/ui/button";
import { currentHeading, OUTLINE_MINIMUM } from "@/features/markdown/outline";
import { revealTicketDescription } from "./description-navigation";

type Heading = { offset: number; text: string; level: number };

const READING_BAND_OFFSET = 120;
const JUMP_SETTLE_MS = 700;

export function TicketOutline({
  column,
  ticketId,
}: {
  column: RefObject<HTMLDivElement | null>;
  ticketId: string;
}) {
  const [headings, setHeadings] = useState<Heading[]>([]);
  const [current, setCurrent] = useState<number>();
  const [expandedForTicket, setExpandedForTicket] = useState<string | null>(
    null,
  );
  const subheadingsOpen = expandedForTicket === ticketId;
  const chosen = useRef<{ offset: number; until: number } | undefined>(
    undefined,
  );
  useLayoutEffect(() => {
    const content = column.current;
    const scroller = content?.closest<HTMLElement>(".detail-scroll");
    if (!content || !scroller) return;

    let elements: HTMLElement[] = [];
    function measure() {
      if (!scroller || elements.length < OUTLINE_MINIMUM) return;
      const line = scroller.getBoundingClientRect().top + READING_BAND_OFFSET;
      const offsets = elements.map((element) => {
        if (element.closest("[hidden]")) return Number.POSITIVE_INFINITY;
        const bounds = element.getBoundingClientRect();
        return bounds.height > 0 || bounds.top !== 0
          ? bounds.top
          : Number.POSITIVE_INFINITY;
      });
      const index = currentHeading(offsets, line);
      const visible =
        index === null
          ? undefined
          : Number(elements[index]?.dataset.headingOffset);
      if (
        chosen.current &&
        (chosen.current.offset === visible || Date.now() > chosen.current.until)
      ) {
        chosen.current = undefined;
      }
      setCurrent(chosen.current?.offset ?? visible);
    }
    let frame = 0;
    const queueMeasure = () => {
      if (frame) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        measure();
      });
    };
    const read = () => {
      // Folded sections keep their headings in the DOM, so a heading can take
      // the reader to a section whose disclosure has not been opened yet.
      elements = Array.from(
        content.querySelectorAll<HTMLElement>(
          ".ticket-description [data-heading-offset]",
        ),
      );
      const next = elements.map((element) => ({
        offset: Number(element.dataset.headingOffset),
        text: element.textContent?.trim() || "Untitled section",
        level: Number(element.tagName.slice(1)),
      }));
      setHeadings((previous) =>
        previous.length === next.length &&
        previous.every(
          (heading, i) =>
            heading.offset === next[i]?.offset &&
            heading.text === next[i].text &&
            heading.level === next[i].level,
        )
          ? previous
          : next,
      );
      measure();
    };
    const release = () => {
      chosen.current = undefined;
      queueMeasure();
    };
    const mutations = new MutationObserver(read);
    mutations.observe(content, {
      childList: true,
      subtree: true,
      characterData: true,
      attributeFilter: ["hidden", "data-heading-offset"],
    });
    const sizes =
      typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver(queueMeasure);
    sizes?.observe(content);
    sizes?.observe(scroller);
    scroller.addEventListener("scroll", queueMeasure, { passive: true });
    const inputEvents = ["wheel", "touchstart", "pointerdown", "keydown"];
    for (const type of inputEvents)
      scroller.addEventListener(type, release, { passive: true });
    read();
    return () => {
      mutations.disconnect();
      sizes?.disconnect();
      cancelAnimationFrame(frame);
      scroller.removeEventListener("scroll", queueMeasure);
      for (const type of inputEvents)
        scroller.removeEventListener(type, release);
    };
  }, [column, ticketId]);

  if (headings.length < OUTLINE_MINIMUM) return null;
  const sectionLevel = Math.max(
    2,
    Math.min(...headings.map(({ level }) => level)),
  );
  const topHeadings = headings.filter(({ level }) => level <= sectionLevel);
  const subCount = headings.length - topHeadings.length;
  const visibleHeadings =
    subheadingsOpen || subCount === 0 ? headings : topHeadings;

  // When subheadings are folded, keep highlighting the enclosing top-level section.
  let displayedCurrent = current;
  if (!subheadingsOpen && current !== undefined) {
    const activeIndex = headings.findIndex(({ offset }) => offset === current);
    if (activeIndex >= 0 && headings[activeIndex]!.level > sectionLevel) {
      for (let i = activeIndex - 1; i >= 0; i--) {
        if (headings[i]!.level <= sectionLevel) {
          displayedCurrent = headings[i]!.offset;
          break;
        }
      }
    }
  }

  return (
    <nav className="ticket-outline" aria-label="On this page">
      <div className="ticket-outline-header">
        <h2 className="ticket-rail-heading">On this page</h2>
        <span className="ticket-outline-count">{headings.length}</span>
      </div>
      <ul>
        {visibleHeadings.map(({ text, level, offset }) => (
          <li key={offset} data-subsection={level > sectionLevel || undefined}>
            <Button
              type="button"
              variant="ghost"
              size="compact"
              title={text}
              aria-current={
                displayedCurrent === offset ? "location" : undefined
              }
              onClick={() => {
                chosen.current = {
                  offset,
                  until: Date.now() + JUMP_SETTLE_MS,
                };
                setCurrent(offset);
                revealTicketDescription(ticketId, { headingOffset: offset });
              }}
            >
              {text}
            </Button>
          </li>
        ))}
      </ul>
      {subCount > 0 && (
        <Button
          type="button"
          variant="ghost"
          size="compact"
          aria-expanded={subheadingsOpen}
          onClick={() =>
            setExpandedForTicket((prev) =>
              prev === ticketId ? null : ticketId,
            )
          }
        >
          {subheadingsOpen ? (
            <ChevronUp aria-hidden="true" />
          ) : (
            <ChevronDown aria-hidden="true" />
          )}
          <span>
            {subheadingsOpen
              ? "Hide subheadings"
              : `+${subCount} ${subCount === 1 ? "subheading" : "subheadings"}`}
          </span>
        </Button>
      )}
    </nav>
  );
}
