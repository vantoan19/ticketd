import {
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
} from "react";
import { Tooltip, TooltipSide } from "@/components/ui/tooltip";
import type { PlanOverviewWork } from "./plan-overview-work";

type Strip = PlanOverviewWork["strip"];
type Status = Strip[number]["group"];

const statusStyles: Record<Status, string> = {
  Done: "done",
  "In review": "review",
  "In progress": "progress",
  Ready: "ready",
  Blocked: "blocked",
  "Held by source": "held",
};

type StripProps = {
  strip: Strip;
  selected: string | null;
  onOpen: (reference: string, trigger: HTMLElement) => void;
};

export function PlanOverviewStrip({ strip, selected, onOpen }: StripProps) {
  if (!strip.length) return null;
  const grouped = strip.length > 60;
  const counts = new Map<Status, number>();
  let current: Status | undefined;
  for (const { ticket, group } of strip) {
    counts.set(group, (counts.get(group) ?? 0) + 1);
    if (selected === ticket.reference) current = group;
  }
  const groups = [...counts.keys()];

  return (
    <TooltipSide side="top">
      <div className="plan-overview-strip-scroll">
        <div
          className="plan-overview-strip"
          role={grouped ? "group" : undefined}
          aria-label={grouped ? "Plan progress" : undefined}
          style={
            {
              "--plan-strip-tickets": grouped ? 0 : strip.length,
            } as CSSProperties
          }
        >
          <div
            className="plan-overview-strip-track"
            aria-hidden={!grouped || undefined}
          >
            {Object.entries(statusStyles).map(([name, status]) => {
              const group = name as Status;
              const count = counts.get(group) ?? 0;
              const label = `${count} ${group.toLowerCase()}`;
              const band = (
                <span
                  key={group}
                  className="plan-overview-strip-band"
                  data-status={status}
                  data-first={group === groups[0] || undefined}
                  data-last={group === groups.at(-1) || undefined}
                  style={{ flexGrow: count }}
                  role={grouped && count ? "img" : undefined}
                  aria-label={grouped && count ? label : undefined}
                  aria-current={(grouped && group === current) || undefined}
                />
              );
              return grouped ? (
                <Tooltip key={group} content={label} disabled={count === 0}>
                  {band}
                </Tooltip>
              ) : (
                band
              );
            })}
          </div>
          {!grouped && (
            <PlanOverviewTicketTargets
              strip={strip}
              selected={selected}
              onOpen={onOpen}
            />
          )}
        </div>
      </div>
    </TooltipSide>
  );
}

function PlanOverviewTicketTargets({ strip, selected, onOpen }: StripProps) {
  const toolbar = useRef<HTMLDivElement>(null);
  const [focused, setFocused] = useState<string | null>(null);
  // Start at the first segment when entering the toolbar, then let Tab leave
  // from whichever segment the arrow keys reached.
  const tabStop = strip.some(({ ticket }) => ticket.reference === focused)
    ? focused
    : strip[0]?.ticket.reference;

  function move(event: KeyboardEvent<HTMLButtonElement>, index: number) {
    let target: number;
    switch (event.key) {
      case "ArrowLeft":
        target = index - 1;
        break;
      case "ArrowRight":
        target = index + 1;
        break;
      case "Home":
        target = 0;
        break;
      case "End":
        target = strip.length - 1;
        break;
      default:
        return;
    }
    event.preventDefault();
    event.stopPropagation();
    toolbar.current?.querySelectorAll("button").item(target)?.focus();
  }

  return (
    <div
      ref={toolbar}
      className="plan-overview-strip-targets"
      role="toolbar"
      aria-label="Plan progress"
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget))
          setFocused(null);
      }}
    >
      {strip.map(({ ticket, group }, index) => {
        const { reference, title } = ticket;
        const name = `${reference} ${title} · ${group}`;
        return (
          <Tooltip key={reference} content={name}>
            <button
              type="button"
              className="plan-overview-strip-target"
              aria-label={name}
              aria-current={selected === reference || undefined}
              tabIndex={tabStop === reference ? 0 : -1}
              onFocus={() => setFocused(reference)}
              onKeyDown={(event) => move(event, index)}
              onClick={(event) => onOpen(reference, event.currentTarget)}
            >
              <span
                className="plan-overview-strip-mark"
                data-status={statusStyles[group]}
                aria-hidden="true"
              />
            </button>
          </Tooltip>
        );
      })}
    </div>
  );
}
