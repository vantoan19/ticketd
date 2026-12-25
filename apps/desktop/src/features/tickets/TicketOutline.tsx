import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type RefObject,
} from "react";
import { Button } from "@/components/ui/button";
import { currentHeading, OUTLINE_MINIMUM } from "@/features/markdown/outline";
import { revealTicketDescription } from "./description-navigation";
import { scrollDetailToElement } from "./detail-scroll";
import { TicketRailToggle } from "./RailSection";

type Heading = { offset: number; text: string; level: number };

const READING_BAND_OFFSET = 120;
const JUMP_SETTLE_MS = 700;
const LATEST_UPDATE_OFFSET = -106;
const DESCRIPTION_OFFSET = -105;
const SECTION_LANDMARKS = [
  {
    offset: LATEST_UPDATE_OFFSET,
    selector:
      '.ticket-decision-card:is([aria-label="Latest update"], [aria-label="Ready for review"], [aria-label="Request from an agent"], [aria-label="Done"], [aria-label="Sent back"])',
  },
  {
    offset: DESCRIPTION_OFFSET,
    selector: ".ticket-description",
    label: "Description",
  },
  {
    offset: -104,
    selector: 'section.subtickets [data-slot="section-header"] h2',
  },
  {
    offset: -101,
    selector: 'section.evidence-section [data-slot="section-header"] h2',
  },
  {
    offset: -101.5,
    selector: "section:has(> .ticket-runs) h2",
  },
  {
    offset: -102,
    selector: 'section.ticket-files [data-slot="section-header"] h2',
  },
  {
    offset: -102.5,
    selector: "section.source-conversation h2",
    label: "Discussion",
  },
  {
    offset: -103,
    selector: 'section.activity [data-slot="section-header"] h2',
  },
] as const;

function headingLabelText(element: HTMLElement): string {
  const directText = Array.from(element.childNodes)
    .filter((node) => node.nodeType === Node.TEXT_NODE)
    .map((node) => node.textContent ?? "")
    .join("")
    .trim();
  return directText || element.textContent?.trim() || "Untitled section";
}

export function TicketOutline({
  column,
  ticketId,
  placement,
}: {
  column: RefObject<HTMLDivElement | null>;
  ticketId: string;
  /** A description with its own headings leads the rail with them; a short
      one lists the page's sections at the rail's end. */
  placement?: "lead" | "trailing";
}) {
  const [headings, setHeadings] = useState<Heading[]>([]);
  const [current, setCurrent] = useState<number>();
  const [outlineOpen, setOutlineOpen] = useState(true);
  const outlineId = useId();
  const [expandedForTicket, setExpandedForTicket] = useState<string | null>(
    null,
  );
  const subheadingsOpen = expandedForTicket === ticketId;
  const chosen = useRef<{ offset: number; until: number } | undefined>(
    undefined,
  );
  const sectionTargets = useRef<Map<number, HTMLElement>>(new Map());
  useLayoutEffect(() => {
    const content = column.current;
    const scroller = content?.closest<HTMLElement>(".detail-scroll");
    if (!content || !scroller) return;

    let tracked: { element: HTMLElement; offset: number }[] = [];
    function measure() {
      if (!scroller || tracked.length === 0) return;
      const line = scroller.getBoundingClientRect().top + READING_BAND_OFFSET;
      const offsets = tracked.map(({ element }) => {
        if (element.closest("[hidden]")) return Number.POSITIVE_INFINITY;
        const bounds = element.getBoundingClientRect();
        return bounds.height > 0 || bounds.top !== 0
          ? bounds.top
          : Number.POSITIVE_INFINITY;
      });
      // Scrolled to the end, the last section can no longer reach the line.
      const end =
        scroller.scrollHeight > scroller.clientHeight &&
        scroller.scrollTop > 0 &&
        scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 1;
      const index = end ? tracked.length - 1 : currentHeading(offsets, line);
      const visible = index === null ? undefined : tracked[index]?.offset;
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
      const described = Array.from(
        content.querySelectorAll<HTMLElement>(
          ".ticket-description [data-heading-offset]",
        ),
      );
      // Only a long description lists its own headings.
      const markdownElements =
        described.length >= OUTLINE_MINIMUM ? described : [];
      const nextTracked: {
        element: HTMLElement;
        offset: number;
        text: string;
        level: number;
      }[] = markdownElements.map((element) => ({
        element,
        offset: Number(element.dataset.headingOffset),
        text: element.textContent?.trim() || "Untitled section",
        level: Number(element.tagName.slice(1)),
      }));
      const nextTargets = new Map<number, HTMLElement>();
      for (const landmark of SECTION_LANDMARKS) {
        if (
          landmark.offset === DESCRIPTION_OFFSET &&
          markdownElements.length > 0
        )
          continue;
        const headingEl = content.querySelector<HTMLElement>(landmark.selector);
        if (!headingEl || headingEl.closest("[hidden]")) continue;
        nextTargets.set(landmark.offset, headingEl);
        nextTracked.push({
          element: headingEl,
          offset: landmark.offset,
          text:
            "label" in landmark
              ? landmark.label
              : landmark.offset === LATEST_UPDATE_OFFSET
                ? (headingEl.getAttribute("aria-label") ?? "")
                : headingLabelText(headingEl),
          level: 2,
        });
      }
      nextTracked.sort(({ element: a }, { element: b }) =>
        a === b
          ? 0
          : a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING
            ? -1
            : 1,
      );
      sectionTargets.current = nextTargets;
      tracked = nextTracked.map(({ element, offset }) => ({ element, offset }));
      const next = nextTracked.map(({ offset, text, level }) => ({
        offset,
        text,
        level,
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
      attributeFilter: ["aria-label", "hidden", "data-heading-offset"],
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

  // Description headings have document offsets; page sections are negative.
  const long = headings.some(({ offset }) => offset >= 0);
  if (headings.length < OUTLINE_MINIMUM) return null;
  if (placement && long !== (placement === "lead")) return null;
  // The newest update sits above the headings it would be listed with.
  const listed = long
    ? headings.filter(({ offset }) => offset !== LATEST_UPDATE_OFFSET)
    : headings;
  const sectionLevel = Math.max(
    2,
    Math.min(...listed.map(({ level }) => level)),
  );
  const topHeadings = listed.filter(({ level }) => level <= sectionLevel);
  const subCount = listed.length - topHeadings.length;
  const visibleHeadings =
    subheadingsOpen || subCount === 0 ? listed : topHeadings;

  // When subheadings are folded, keep highlighting the enclosing top-level section.
  let displayedCurrent =
    long && current === LATEST_UPDATE_OFFSET ? listed[0]?.offset : current;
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
        <h2 className="ticket-rail-heading">
          <TicketRailToggle
            controls={outlineId}
            expanded={outlineOpen}
            onToggle={() => setOutlineOpen((open) => !open)}
          >
            On this page
          </TicketRailToggle>
        </h2>
        {long && <span className="ticket-outline-count">{listed.length}</span>}
      </div>
      <div id={outlineId} className="ticket-outline-body" hidden={!outlineOpen}>
        <ul>
          {visibleHeadings.map(({ text, level, offset }) => (
            <li
              key={offset}
              data-subsection={level > sectionLevel || undefined}
            >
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
                  if (offset < 0) {
                    const target = sectionTargets.current.get(offset);
                    const scroller =
                      column.current?.closest<HTMLElement>(".detail-scroll");
                    if (target) {
                      target.tabIndex = -1;
                      target.focus({ preventScroll: true });
                      if (scroller) scrollDetailToElement(scroller, target, 24);
                    }
                  } else {
                    revealTicketDescription(ticketId, {
                      headingOffset: offset,
                    });
                  }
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
              <DesktopIcon name="ChevronUp" size={14} />
            ) : (
              <DesktopIcon name="ChevronDown" size={14} />
            )}
            <span>
              {subheadingsOpen
                ? "Hide subheadings"
                : `+${subCount} ${subCount === 1 ? "subheading" : "subheadings"}`}
            </span>
          </Button>
        )}
      </div>
    </nav>
  );
}
