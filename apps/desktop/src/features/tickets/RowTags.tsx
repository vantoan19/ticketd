import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { TagChoiceIcon } from "./TagChoiceIcon";
import { TicketTagPill, type TagIconSurface } from "./TicketTagPill";
import { fittingTags } from "./ticket-row";
import { ticketTagLabel, type TicketTagDisplay } from "./ticket-tag-display";

// A single observer serves the measured lanes of a list or board.
let lines: ResizeObserver | null = null;
const refits = new Map<Element, () => void>();
export function observeTagLine(line: Element, fit: () => void) {
  lines ??= new ResizeObserver((entries) => {
    for (const entry of entries) refits.get(entry.target)?.();
  });
  refits.set(line, fit);
  lines.observe(line);
  return () => {
    refits.delete(line);
    lines?.unobserve(line);
  };
}

export function RowTags({
  tags,
  ledger = false,
  interactive = true,
  keyboard = true,
  beside,
  iconSurface = "list",
}: {
  tags: readonly TicketTagDisplay[];
  ledger?: boolean;
  interactive?: boolean;
  keyboard?: boolean;
  beside?: RefObject<HTMLElement | null>;
  iconSurface?: TagIconSurface;
}) {
  const box = useRef<HTMLSpanElement>(null);
  const measure = useRef<HTMLSpanElement>(null);
  const [fit, setFit] = useState({ shown: 1, compact: false });
  const countSizes = Array.from(
    { length: String(tags.length).length },
    (_, digit) => 10 ** digit,
  );
  useLayoutEffect(() => {
    const lane = box.current;
    const samples = measure.current;
    if (!lane || !samples) return;
    const list = ledger ? lane.closest(".ticket-list") : null;
    const context = beside?.current;
    const refit = () => {
      const compact = !!list?.matches('[data-width~="max-999"]');
      const widths = Array.from(
        samples.children,
        (pill) => pill.getBoundingClientRect().width,
      );
      const countWidths = widths.splice(tags.length);
      const room = lane.clientWidth - (context ? context.offsetWidth + 8 : 0);
      const unmeasured =
        lane.clientWidth === 0 || widths.some((width) => width === 0);
      const shown =
        compact || unmeasured
          ? iconSurface === "navigator"
            ? tags.length
            : 1
          : fittingTags(
              widths,
              room,
              (count) => countWidths[String(count).length - 1] ?? 24,
            );
      setFit((previous) =>
        previous.shown === shown && previous.compact === compact
          ? previous
          : { shown, compact },
      );
    };
    refit();
    if (typeof ResizeObserver === "undefined") return;
    // Sample dimensions also change when the application font first loads.
    const releaseLane = observeTagLine(lane, refit);
    const releaseSamples = observeTagLine(samples, refit);
    const releaseContext = context && observeTagLine(context, refit);
    return () => {
      releaseLane();
      releaseSamples();
      releaseContext?.();
    };
  }, [tags, ledger, beside, iconSurface]);
  if (tags.length === 0) return null;
  const visible = Math.min(fit.shown, tags.length);
  const hidden = fit.compact ? [] : tags.slice(visible);
  return (
    <span className="ticket-row-tags" ref={box}>
      {tags.slice(0, visible).map((tag) => (
        <TicketTagPill
          key={tag.name}
          tag={tag}
          disclosure={interactive ? "focus" : "none"}
          keyboard={keyboard}
          iconSurface={iconSurface}
        />
      ))}
      {hidden.length > 0 &&
        (interactive ? (
          <MoreTags tags={hidden} keyboard={keyboard} />
        ) : (
          <span className="ticket-more-tags">+{hidden.length}</span>
        ))}
      <span className="ticket-tag-measure" ref={measure} aria-hidden>
        {tags.map((tag) => (
          <TicketTagPill
            key={tag.name}
            tag={tag}
            disclosure="none"
            measure
            iconSurface={iconSurface}
          />
        ))}
        {countSizes.map((count) => (
          <span
            key={count}
            className="ticket-more-tags"
            data-tag-sample={`+${count}`}
          />
        ))}
      </span>
    </span>
  );
}

export function MoreTags({
  tags,
  keyboard,
  library = false,
}: {
  tags: readonly TicketTagDisplay[];
  keyboard: boolean;
  library?: boolean;
}) {
  const [mode, setMode] = useState<"closed" | "preview" | "pinned">("closed");
  const button = useRef<HTMLButtonElement>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const restore = useRef(false);
  const hovering = useRef(false);
  useLayoutEffect(() => () => clearTimeout(timer.current), []);
  const cancelClose = () => clearTimeout(timer.current);
  function preview() {
    cancelClose();
    setMode((previous) => (previous === "pinned" ? previous : "preview"));
  }
  function leave() {
    hovering.current = false;
    cancelClose();
    timer.current = setTimeout(() => {
      if (document.activeElement !== button.current) {
        setMode((previous) => (previous === "preview" ? "closed" : previous));
      }
    }, 140);
  }
  function escape(event: { preventDefault(): void }) {
    event.preventDefault();
    cancelClose();
    restore.current = true;
    button.current?.focus({ preventScroll: true });
    restore.current = false;
    setMode("closed");
  }
  return (
    <Popover
      open={mode !== "closed"}
      onOpenChange={(open) => {
        if (!open) setMode("closed");
      }}
    >
      <PopoverTrigger asChild>
        <button
          ref={button}
          type="button"
          className="ticket-more-tags"
          tabIndex={keyboard ? 0 : -1}
          aria-label={`Show ${tags.length} more ${tags.length === 1 ? "tag" : "tags"}`}
          onFocus={() => {
            if (!restore.current) preview();
          }}
          onBlur={() => {
            if (!hovering.current) leave();
          }}
          onPointerEnter={(event) => {
            if (event.pointerType === "touch") return;
            hovering.current = true;
            preview();
          }}
          onPointerLeave={leave}
          onClick={(event) => {
            event.preventDefault();
            cancelClose();
            setMode((previous) =>
              previous === "pinned" ? "closed" : "pinned",
            );
          }}
          onKeyDown={(event) => {
            if (event.key === "Escape" && mode !== "closed") {
              event.stopPropagation();
              escape(event);
            }
          }}
        >
          +{tags.length}
        </button>
      </PopoverTrigger>
      <PopoverContent
        variant="tag-overflow"
        data-library-tag-overflow={library || undefined}
        aria-label="More tags"
        side="top"
        align="end"
        onOpenAutoFocus={(event) => event.preventDefault()}
        onCloseAutoFocus={(event) => event.preventDefault()}
        onEscapeKeyDown={escape}
        onPointerEnter={() => {
          hovering.current = true;
          cancelClose();
        }}
        onPointerLeave={leave}
      >
        <ul>
          {tags.map((tag) => (
            <li
              key={tag.name}
              aria-label={ticketTagLabel(tag)}
              aria-description={tag.description ?? undefined}
            >
              <TagChoiceIcon color={tag.color} icon={tag.icon} size="small" />
              <span>{tag.name}</span>
            </li>
          ))}
        </ul>
      </PopoverContent>
    </Popover>
  );
}
