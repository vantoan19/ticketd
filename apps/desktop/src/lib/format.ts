/*
 * The one time and count module (DESIGN.md section 12, proposal P17). Every
 * count, plural, "N of M" and time in the interface comes from here, so the
 * same thing always reads the same way:
 *
 * - `plural(3, "ticket")` → "3 tickets"; `noun(1, "ticket")` → "ticket".
 * - `formatCount(12480)` → "12k".
 * - `ofTotal(3, 12)` → "3 of 12", only for filtered-of-total.
 * - `compactAgo` for trailing columns ("4h", "2d", then "Nov 2").
 * - `relativeDateTime` for sentences ("5 h ago", then "Nov 2").
 * - `formatTime` for clock times in transcripts (OS locale, 12/24h).
 * - `formatDateTime` for the exact local time in a tooltip.
 * - `listTime` for a list row's time: "23:43", "Mon", "25 Nov", then "25 Nov 2025".
 * - `dayLabel` for a day heading: "Today", "Yesterday", then "Tuesday 22 December".
 */

// Making a formatter costs far more than using one, and a list formats hundreds of dates.
// One made before the computer changed time zone would keep the old zone.
const formatters = new Map<string, Intl.DateTimeFormat>();
let offset = new Date().getTimezoneOffset();

function format(
  date: Date,
  options: Intl.DateTimeFormatOptions,
  locale?: string,
): string {
  const now = new Date().getTimezoneOffset();
  if (now !== offset) {
    offset = now;
    formatters.clear();
  }
  const key = JSON.stringify([locale, options]);
  let formatter = formatters.get(key);
  if (!formatter) {
    formatter = new Intl.DateTimeFormat(locale, options);
    formatters.set(key, formatter);
  }
  return formatter.format(date);
}

/** The noun for a count: "ticket" for 1, "tickets" otherwise. */
export function noun(count: number, singular: string, pluralForm?: string) {
  return count === 1 ? singular : (pluralForm ?? `${singular}s`);
}

/**
 * A count on screen: exact with separators up to 9,999 ("1,318"), then whole
 * thousands ("12k"). Screen readers get the exact number (see `Count`).
 */
export function formatCount(count: number): string {
  return count < 10_000
    ? count.toLocaleString("en-US")
    : `${Math.round(count / 1000).toLocaleString("en-US")}k`;
}

/** A count and its noun: "1 comment", "3 comments", "1,284 tickets". */
export function plural(
  count: number,
  singular: string,
  pluralForm?: string,
): string {
  return `${count.toLocaleString("en-US")} ${noun(count, singular, pluralForm)}`;
}

/** Filtered of total: "3 of 12". Only where a filter narrows a known total. */
export function ofTotal(shown: number, total: number): string {
  return `${formatCount(shown)} of ${formatCount(total)}`;
}

/** Locale date and time for a stored timestamp, or the raw value if it is not a date. */
export function formatDateTime(
  timestamp: string,
  timeStyle: "short" | "medium" = "short",
): string {
  const date = new Date(timestamp);
  return Number.isNaN(date.getTime())
    ? timestamp
    : format(date, { dateStyle: "medium", timeStyle });
}

/** Locale time of day for a date, such as 9:00 AM or 09:00. */
export function formatTime(date: Date): string {
  return format(date, { hour: "numeric", minute: "2-digit" });
}

const DAY = 86_400_000;

/** Midnight at the start of the date's local day, in milliseconds. */
export function startOfLocalDay(date: Date): number {
  return new Date(
    date.getFullYear(),
    date.getMonth(),
    date.getDate(),
  ).getTime();
}

/** "Nov 2", with the year only when it is not this year. */
function shortDate(then: Date, now: number): string {
  return format(then, {
    month: "short",
    day: "numeric",
    ...(then.getFullYear() !== new Date(now).getFullYear()
      ? { year: "numeric" }
      : {}),
  });
}

/** Reading time for sentences: "5 h ago"; a calendar date after a week. */
export function relativeDateTime(timestamp: string, now = Date.now()): string {
  const then = new Date(timestamp);
  if (Number.isNaN(then.getTime())) return timestamp;
  const minutes = Math.max(0, Math.floor((now - then.getTime()) / 60_000));
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes} min ago`;
  if (minutes < 1440) return `${Math.floor(minutes / 60)} h ago`;
  if (minutes < 10080) return `${Math.floor(minutes / 1440)} d ago`;
  return shortDate(then, now);
}

/** A record's age as a short sentence: "12m ago", "2h ago", "Yesterday", "3d ago", then "Nov 2". */
export function agoSentence(timestamp: string, now = Date.now()): string {
  const then = new Date(timestamp);
  if (Number.isNaN(then.getTime())) return timestamp;
  const minutes = Math.max(0, Math.floor((now - then.getTime()) / 60_000));
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes}m ago`;
  if (minutes < 1440) return `${Math.floor(minutes / 60)}h ago`;
  const days = Math.floor(minutes / 1440);
  if (days === 1) {
    // Yesterday means the calendar day before, not just 24 to 48 hours ago.
    const today = new Date(now);
    const yesterday = new Date(
      today.getFullYear(),
      today.getMonth(),
      today.getDate() - 1,
    );
    if (then.toDateString() === yesterday.toDateString()) return "Yesterday";
  }
  if (days < 7) return `${days}d ago`;
  return shortDate(then, now);
}

/** The day a stored time fell on: "Dec 2", with the year when it is not this year. */
export function formatDay(timestamp: string, now = Date.now()): string {
  const date = new Date(timestamp);
  return Number.isNaN(date.getTime()) ? timestamp : shortDate(date, now);
}

/** A row's age in words: "12 min ago", "3 hr ago", "Yesterday", then "Dec 23". */
export function agoInWords(timestamp: string, now = Date.now()): string {
  const then = new Date(timestamp);
  if (Number.isNaN(then.getTime())) return timestamp;
  const minutes = Math.max(0, Math.floor((now - then.getTime()) / 60_000));
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes} min ago`;
  if (minutes < 1440) return `${Math.floor(minutes / 60)} hr ago`;
  const days = Math.round(
    (startOfLocalDay(new Date(now)) - startOfLocalDay(then)) / DAY,
  );
  return days === 1 ? "Yesterday" : shortDate(then, now);
}

/** Shortest reading age for trailing columns: "now", "2m", "1h", "3d", then "Nov 2". */
export function compactAgo(timestamp: string, now = Date.now()): string | null {
  const then = new Date(timestamp);
  if (Number.isNaN(then.getTime())) return null;
  const minutes = Math.max(0, Math.floor((now - then.getTime()) / 60_000));
  if (minutes < 1) return "now";
  if (minutes < 60) return `${minutes}m`;
  if (minutes < 1440) return `${Math.floor(minutes / 60)}h`;
  if (minutes < 10080) return `${Math.floor(minutes / 1440)}d`;
  return shortDate(then, now);
}

/**
 * The time a list row shows, by calendar day: the time of day today, a weekday for the
 * six days before, the day and month this year, and the full date before that.
 */
export function listTime(
  timestamp: string,
  now = Date.now(),
  locale?: string,
): string | null {
  const then = new Date(timestamp);
  if (Number.isNaN(then.getTime())) return null;
  const days = Math.round(
    (startOfLocalDay(new Date(now)) - startOfLocalDay(then)) / DAY,
  );
  if (days === 0)
    return format(then, { hour: "numeric", minute: "2-digit" }, locale);
  if (days > 0 && days < 7) return format(then, { weekday: "short" }, locale);
  return format(
    then,
    {
      day: "numeric",
      month: "short",
      ...(then.getFullYear() !== new Date(now).getFullYear()
        ? { year: "numeric" }
        : {}),
    },
    locale,
  );
}

/** A day heading: "Today", "Yesterday", then the weekday and date, by the local
 *  calendar, with the year only when it is not this year. */
export function dayLabel(
  timestamp: string,
  now = Date.now(),
  locale?: string,
): string {
  const then = new Date(timestamp);
  const today = new Date(now);
  const yesterday = new Date(today);
  yesterday.setDate(today.getDate() - 1);
  if (then.toDateString() === today.toDateString()) return "Today";
  if (then.toDateString() === yesterday.toDateString()) return "Yesterday";
  return then.toLocaleDateString(locale, {
    weekday: "long",
    day: "numeric",
    month: "long",
    ...(then.getFullYear() !== today.getFullYear() ? { year: "numeric" } : {}),
  });
}

/** Local clock time when `retryAfter` is still in the future, or null once past/unset. */
export function pauseDeadline(
  retryAfter: string | null | undefined,
  now = Date.now(),
): string | null {
  if (!retryAfter) return null;
  const timestamp = Date.parse(retryAfter);
  if (!Number.isFinite(timestamp) || timestamp <= now) return null;
  return timestamp - now < DAY
    ? formatTime(new Date(timestamp))
    : formatDateTime(retryAfter);
}
