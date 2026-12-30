import { useState, type KeyboardEvent, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import { PopoverFooter } from "@/components/ui/popover-footer";
import { formatDay, STORED_DAYS, localToday, weekStart } from "./fields";
import { monthDays, weekdayHeads } from "./fields-editor";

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
  invalid,
  reason,
}: {
  value: string | null;
  text: string;
  onText: (text: string) => void;
  onSubmit: () => void;
  onPick: (day: string | null) => void;
  /** Marks the box, when what was typed isn't a day. */
  invalid?: { "aria-invalid"?: boolean; "aria-describedby"?: string };
  /** Why, right under the box. */
  reason?: ReactNode;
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
          {...invalid}
          value={text}
          placeholder="Type a date"
          onFocus={(event) => event.currentTarget.select()}
          onChange={(event) => onText(event.currentTarget.value)}
          onKeyDown={(event) => {
            if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
            event.preventDefault();
            onSubmit();
          }}
        />
        {reason}
        <div className="month-head">
          <span>
            {new Intl.DateTimeFormat(undefined, {
              ...STORED_DAYS,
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
          {weekdayHeads(days).map((name, index) => (
            <span key={days[index]} className="month-name" aria-hidden="true">
              {name}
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
