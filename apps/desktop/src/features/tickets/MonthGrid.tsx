import { useState, type KeyboardEvent } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import { PopoverFooter } from "@/components/ui/popover-footer";
import { formatDay, localToday, monthDays, weekStart } from "./fields";

const STEPS: Record<string, number> = {
  ArrowLeft: -1,
  ArrowRight: 1,
  ArrowUp: -7,
  ArrowDown: 7,
};

/** A box to type a day in, and a month to pick one from. */
export function MonthGrid({
  value,
  text,
  onText,
  onSubmit,
  onPick,
}: {
  value: string | null;
  text: string;
  onText: (text: string) => void;
  onSubmit: () => void;
  onPick: (day: string | null) => void;
}) {
  const today = localToday();
  const [month, setMonth] = useState((value ?? today).slice(0, 7));
  const days = monthDays(month, weekStart());
  const first = new Date(`${month}-01T00:00:00Z`);
  const move = (by: number) => {
    const next = new Date(first);
    next.setUTCMonth(first.getUTCMonth() + by);
    setMonth(next.toISOString().slice(0, 7));
  };
  // One day takes Tab; the arrows move between the days.
  const reached =
    [value, today].find((day) => day?.startsWith(month)) ?? `${month}-01`;
  function walk(event: KeyboardEvent<HTMLDivElement>) {
    const step = STEPS[event.key];
    if (!step) return;
    const buttons = [...event.currentTarget.querySelectorAll("button")];
    const next =
      buttons[buttons.indexOf(event.target as HTMLButtonElement) + step];
    if (!next) return;
    event.preventDefault();
    next.focus();
  }
  return (
    <>
      <div className="month">
        <Input
          aria-label="Date"
          value={text}
          placeholder="Type a date"
          onFocus={(event) => event.currentTarget.select()}
          onChange={(event) => onText(event.currentTarget.value)}
          onKeyDown={(event) => {
            if (event.key !== "Enter") return;
            event.preventDefault();
            onSubmit();
          }}
        />
        <div className="month-head">
          <span>
            {new Intl.DateTimeFormat(undefined, {
              month: "long",
              year: "numeric",
              timeZone: "UTC",
            }).format(first)}
          </span>
          <IconButton
            label="Previous month"
            size="icon-compact"
            onClick={() => move(-1)}
          >
            <DesktopIcon name="ChevronLeft" size={14} />
          </IconButton>
          <IconButton
            label="Next month"
            size="icon-compact"
            onClick={() => move(1)}
          >
            <DesktopIcon name="ChevronRight" size={14} />
          </IconButton>
        </div>
        <div
          className="month-grid"
          role="group"
          aria-label="Days"
          onKeyDown={walk}
        >
          {days.slice(0, 7).map((day) => (
            <span key={day} className="month-name" aria-hidden="true">
              {new Intl.DateTimeFormat(undefined, {
                weekday: "short",
                timeZone: "UTC",
              })
                .format(new Date(`${day}T00:00:00Z`))
                .slice(0, 2)}
            </span>
          ))}
          {days.map((day) => (
            <button
              key={day}
              type="button"
              tabIndex={day === reached ? 0 : -1}
              data-out={!day.startsWith(month) || undefined}
              data-today={day === today || undefined}
              aria-pressed={day === value}
              aria-label={formatDay(day, { weekday: true })}
              onClick={() => onPick(day)}
            >
              {Number(day.slice(8))}
            </button>
          ))}
        </div>
      </div>
      <PopoverFooter
        leading={
          value ? (
            <Button variant="ghost" size="compact" onClick={() => onPick(null)}>
              Clear
            </Button>
          ) : undefined
        }
        trailing={
          <Button variant="ghost" size="compact" onClick={() => onPick(today)}>
            Today
          </Button>
        }
      />
    </>
  );
}
