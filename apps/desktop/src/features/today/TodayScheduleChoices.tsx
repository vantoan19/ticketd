import { Button } from "@/components/ui/button";
import type { TodayBucket } from "@/lib/api/today";
import { formatDate, nextDate } from "./today-date";

export function TodayScheduleChoices({
  day,
  onSchedule,
}: {
  day: string;
  onSchedule: (bucket: TodayBucket) => void;
}) {
  return (
    <div className="grid gap-1">
      {Array.from({ length: 7 }, (_, offset) => nextDate(day, offset + 1)).map(
        (date) => (
          <Button
            key={date}
            type="button"
            size="sm"
            variant="ghost"
            className="justify-start"
            onClick={() => onSchedule({ date })}
          >
            {formatDate(date, {
              weekday: "long",
              month: "short",
              day: "numeric",
            })}
          </Button>
        ),
      )}
      <Button
        type="button"
        size="sm"
        variant="ghost"
        className="justify-start"
        onClick={() => onSchedule("later")}
      >
        Later
      </Button>
      <label className="grid gap-1 text-sm">
        Pick a date
        <input
          type="date"
          min={day}
          className="rounded-sm border border-border px-2 py-1"
          onChange={(event) => {
            const { value, validity } = event.currentTarget;
            if (value && validity.valid && value >= day)
              onSchedule({ date: value });
          }}
        />
      </label>
    </div>
  );
}
