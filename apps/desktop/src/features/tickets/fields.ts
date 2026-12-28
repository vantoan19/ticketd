// What the app shows of a Project's fields: which rows and card values, and how a value
// reads and is typed. The core checks and stores every value.
import type { FieldValue, ProjectField } from "@/lib/api/client";

/** A calendar day is read and written at UTC midnight, so no time zone moves it. */
const atUtc = (day: string) => new Date(`${day}T00:00:00Z`);
const isoDay = (date: Date) => date.toISOString().slice(0, 10);
const pad = (n: number) => String(n).padStart(2, "0");

/** The person's calendar day. */
export function localToday(): string {
  const now = new Date();
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

/** "Dec 4", with the year when it is not this one. */
export function formatDay(
  day: string,
  { locale, weekday }: { locale?: string; weekday?: boolean } = {},
): string {
  const date = atUtc(day);
  if (Number.isNaN(date.getTime())) return day;
  return new Intl.DateTimeFormat(locale, {
    timeZone: "UTC",
    month: "short",
    day: "numeric",
    ...(weekday && { weekday: "short" }),
    ...(!day.startsWith(localToday().slice(0, 4)) && { year: "numeric" }),
  }).format(date);
}

/** The first day of the week where the person is: 0 is Sunday. */
export function weekStart(locale: string = navigator.language): number {
  type Week = { firstDay: number };
  const found = new Intl.Locale(locale) as Intl.Locale & {
    getWeekInfo?: () => Week;
    weekInfo?: Week;
  };
  return ((found.getWeekInfo?.() ?? found.weekInfo)?.firstDay ?? 7) % 7;
}

/** The whole weeks that hold the month "YYYY-MM". */
export function monthDays(month: string, firstDay: number): string[] {
  const first = atUtc(`${month}-01`);
  const lead = (first.getUTCDay() - firstDay + 7) % 7;
  const last = new Date(
    Date.UTC(first.getUTCFullYear(), first.getUTCMonth() + 1, 0),
  );
  const count = Math.ceil((lead + last.getUTCDate()) / 7) * 7;
  return Array.from({ length: count }, (_, index) =>
    isoDay(new Date(first.getTime() + (index - lead) * 86_400_000)),
  );
}

function monthNames(locale: string | undefined) {
  const names = new Map<string, number>();
  for (const where of ["en-US", locale])
    for (const month of ["short", "long"] as const) {
      const format = new Intl.DateTimeFormat(where, {
        month,
        timeZone: "UTC",
      });
      for (let index = 0; index < 12; index++)
        names.set(
          format
            .format(new Date(Date.UTC(2026, index, 1)))
            .toLowerCase()
            .replace(".", ""),
          index + 1,
        );
    }
  return names;
}

/**
 * The day typed into the box: null when it is empty. What can't be read goes on as
 * typed, so that the core says what it accepts.
 */
export function parseDay(text: string, locale?: string): string | null {
  const typed = text.trim();
  if (!typed) return null;
  if (/^\d{4}-\d{2}-\d{2}$/.test(typed)) return typed;
  const words = typed.toLowerCase().match(/[\p{L}\d]+/gu) ?? [];
  const names = monthNames(locale);
  const month = words.map((word) => names.get(word)).find(Boolean);
  const numbers = words.filter((word) => /^\d+$/.test(word)).map(Number);
  let year: number | undefined;
  let monthNumber: number | undefined;
  let day: number | undefined;
  if (month) {
    monthNumber = month;
    [day, year] = numbers;
  } else if (numbers.length >= 2 && words.length === numbers.length) {
    // The order of day and month is the person's.
    const order = new Intl.DateTimeFormat(locale)
      .formatToParts(new Date(2026, 0, 2))
      .filter(({ type }) => type === "day" || type === "month")
      .map(({ type }) => type);
    const [a, b] = numbers;
    [monthNumber, day] = order[0] === "month" ? [a, b] : [b, a];
    year = numbers[2];
  }
  if (!monthNumber || !day) return typed;
  year ??= Number(localToday().slice(0, 4));
  // Not through Date, which would roll Feb 30 into March.
  return `${year}-${pad(monthNumber)}-${pad(day)}`;
}

export function formatNumber(
  value: number,
  locale?: string,
  { grouping = true }: { grouping?: boolean } = {},
): string {
  return new Intl.NumberFormat(locale, {
    maximumFractionDigits: 20,
    useGrouping: grouping,
  }).format(value);
}

/** The number typed in the person's format, in the form the core reads. */
export function parseNumber(text: string, locale?: string): string | null {
  const typed = text.trim();
  if (!typed) return null;
  const parts = new Intl.NumberFormat(locale).formatToParts(12345.6);
  const part = (type: string) =>
    parts.find((found) => found.type === type)?.value ?? "";
  const group = `[${part("group").replace(/\s/g, "\\s")}]`;
  const point = `[${part("decimal")}]`;
  const grouped = new RegExp(
    `^[+-]?\\d{1,3}(?:(?:${group}\\d{2,3})*${group}\\d{3})?(?:${point}\\d*)?$`,
  );
  if (!grouped.test(typed)) return typed;
  return typed
    .replace(new RegExp(group, "g"), "")
    .replace(new RegExp(point), ".");
}

/** A link without the scheme every web address has. */
export const shortLink = (link: string) => link.replace(/^https?:\/\//, "");

/** A value the way a row, a card and a tooltip write it. */
export function fieldWords({ type, value }: FieldValue): string {
  if (Array.isArray(value)) return value.map(({ name }) => name).join(", ");
  if (typeof value === "object") return value.name;
  if (typeof value === "number") return formatNumber(value);
  if (typeof value === "boolean") return "Yes";
  if (type === "date") return formatDay(value);
  return type === "link" ? shortLink(value) : value;
}

type Held = {
  tags: readonly string[];
  fields?: readonly FieldValue[] | undefined;
  assigned_agent?: unknown;
};

/**
 * Which of a Project's fields a ticket shows, and how many wait. A field limited to
 * other types isn't offered, and a value never hides. In the rail, a value, a field on
 * cards and a field for this type show; the strip shows the filled fields on cards.
 */
export function fieldRows(
  fields: readonly ProjectField[],
  ticket: Held,
  {
    rail,
    all,
    picking = false,
  }: { rail: boolean; all: boolean; picking?: boolean },
) {
  const has = (field: ProjectField) =>
    field.type === "agent"
      ? !!ticket.assigned_agent
      : !!ticket.fields?.some(({ id }) => id === field.id);
  const offered = fields.filter(
    (field) =>
      !field.types.length ||
      field.types.some((type) => ticket.tags.includes(type)) ||
      has(field),
  );
  const counted = rail ? offered : offered.filter(has);
  const rests = counted.filter((field) =>
    rail
      ? !(has(field) || field.on_cards || field.types.length > 0)
      : !field.on_cards,
  );
  const shown = counted.filter(
    (field) =>
      all || !rests.includes(field) || (picking && field.type === "agent"),
  );
  return { shown, hidden: rests.length };
}

/** The values a ticket holds that its Project has no field for, and whose they are. */
export function keptFields(
  projects: readonly {
    id: string;
    name: string;
    fields?: readonly ProjectField[] | undefined;
  }[],
  ticket: {
    project_id: string | null;
    fields?: readonly FieldValue[] | undefined;
  },
) {
  const own = projects.find(({ id }) => id === ticket.project_id)?.fields;
  const values = (ticket.fields ?? []).filter(
    ({ id }) => !own?.some((field) => field.id === id),
  );
  // ponytail: the Project that has most of them; the history would say which it
  // left, if two Projects ever share the same fields.
  const count = (project: (typeof projects)[number]) =>
    values.filter(({ id }) => project.fields?.some((field) => field.id === id))
      .length;
  const source = [...projects].sort((a, b) => count(b) - count(a))[0];
  return {
    from: source && count(source) > 0 ? source.name : null,
    values,
  };
}

/** The values a card shows, in the Project's order. The Agent has its face. */
export function cardFields(
  fields: readonly ProjectField[],
  ticket: { fields?: readonly FieldValue[] | undefined },
): FieldValue[] {
  return fields.flatMap((field) => {
    const held =
      field.on_cards && field.type !== "agent"
        ? ticket.fields?.find(({ id }) => id === field.id)
        : undefined;
    return held ? [held] : [];
  });
}
