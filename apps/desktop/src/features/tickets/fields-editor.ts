import type { FieldInput, ProjectField } from "@/lib/api/client";
// Input parsers and calendar helpers for editing and filtering Project fields.
// Kept separate from `fields.ts` so boot-time ticket listing only loads display helpers.
import { localToday, STORED_DAYS, withScheme } from "./fields";

const atUtc = (day: string) => new Date(`${day}T00:00:00Z`);
const isoDay = (date: Date) => date.toISOString().slice(0, 10);
const pad = (n: number) => String(n).padStart(2, "0");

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

// Dots go: they end short names ("janv.") and part the numbers of a date.
const plain = (text: string) =>
  text
    .toLowerCase()
    // A dot inside a name ("ม.ค.") keeps it one word.
    .replace(/(?<=\p{L}\p{M}*)\.(?=\p{L})/gu, "")
    .replaceAll(".", " ")
    .replace(/\s+/g, " ")
    .trim();

// A letter carries its marks: Thai vowels are marks.
const WORD = /\p{L}[\p{L}\p{M}]*/gu;

/** A language's own words around a day: weekday names, what names a month, and the rest. */
function dayWords(locale: string | undefined) {
  const months = new Map<string, number>();
  const weekdays = new Set<string>();
  // "4th" is read, too.
  const fillers = new Set(["st", "nd", "rd", "th"]);
  for (const where of ["en-US", locale]) {
    const seen = new Map<string, Set<number>>();
    for (const style of ["short", "long"] as const) {
      const base = {
        ...STORED_DAYS,
        timeZone: "UTC",
        month: style,
        day: "numeric",
      } as const;
      const named = new Intl.DateTimeFormat(where, { ...base, weekday: style });
      for (let day = 1; day <= 7; day++)
        for (const { type, value } of named.formatToParts(
          Date.UTC(2026, 0, day),
        ))
          if (type === "weekday") weekdays.add(plain(value));
      for (const format of [
        new Intl.DateTimeFormat(where, base),
        new Intl.DateTimeFormat(where, { ...base, year: "numeric" }),
      ])
        for (let month = 1; month <= 12; month++)
          for (const word of plain(
            format.format(Date.UTC(2026, month - 1, 1)),
          ).match(WORD) ?? [])
            seen.set(word, (seen.get(word) ?? new Set()).add(month));
    }
    // A word of one month names it ("gen"); one that several share doesn't ("de", "月").
    for (const [word, of] of seen)
      if (of.size === 1) months.set(word, [...of][0]!);
      else fillers.add(word);
  }
  return { months, weekdays, fillers };
}

const DIGITS = /^\d+$/;

/**
 * The day typed into the box: null when it is empty. What can't be read goes on as
 * typed, so that the core says what it accepts.
 */
export function parseDay(text: string, locale?: string): string | null {
  const typed = plain(text);
  if (!typed) return null;
  const { months, weekdays, fillers } = dayWords(locale);
  const read = (words: string): string | null => {
    let month: number | undefined;
    const numbers: string[] = [];
    for (const word of words.match(/\p{L}[\p{L}\p{M}]*|\d+/gu) ?? []) {
      if (DIGITS.test(word)) numbers.push(word);
      else if (month === undefined && months.has(word))
        month = months.get(word);
      else if (!fillers.has(word)) return null;
    }
    let year: string | undefined;
    let day: number;
    const fourFirst = numbers[0]?.length === 4;
    if (month !== undefined) {
      if (numbers.length < 1 || numbers.length > 2) return null;
      if (fourFirst) year = numbers.shift();
      day = Number(numbers[0]);
      year ??= numbers[1];
    } else if (fourFirst) {
      if (numbers.length !== 3) return null;
      year = numbers[0];
      month = Number(numbers[1]);
      day = Number(numbers[2]);
    } else {
      if (numbers.length < 2 || numbers.length > 3) return null;
      // The order of day and month is the person's, and with words ("1月3日") the
      // language's: Hong Kong writes 3/1 and 1月3日.
      const order = new Intl.DateTimeFormat(locale, {
        ...STORED_DAYS,
        day: "numeric",
        month: /\p{L}/u.test(words) ? "short" : "numeric",
      })
        .formatToParts(new Date(2026, 0, 2))
        .find(({ type }) => type === "day" || type === "month")?.type;
      const [first, second] = [Number(numbers[0]), Number(numbers[1])];
      [month, day] = order === "month" ? [first, second] : [second, first];
      year = numbers[2];
    }
    if (year?.length === 2) year = `20${year}`;
    year ??= localToday().slice(0, 4);
    if (year.length !== 4 || !(month! >= 1 && month! <= 12)) return null;
    if (!(day >= 1 && day <= 31)) return null;
    return `${year}-${pad(month!)}-${pad(day)}`;
  };
  // As it stands first: "mar" is March as well as Tuesday in Spanish. Then without a
  // weekday, wherever it stands: Chinese writes it against the day.
  // Its letters can stand in a month's name too: "szept. 11., P".
  const cut = (name: string, at: number) =>
    `${typed.slice(0, at)} ${typed.slice(at + name.length)}`;
  const names = [...weekdays]
    .filter((name) => typed.includes(name))
    .sort((a, b) => typed.indexOf(a) - typed.indexOf(b) || b.length - a.length);
  for (const words of [
    typed,
    ...names.map((name) => cut(name, typed.indexOf(name))),
    ...names.map((name) => cut(name, typed.lastIndexOf(name))),
  ]) {
    const day = read(words);
    if (day) return day;
  }
  return text;
}

/** The heads of a month's columns: two letters, unless two of them would read alike. */
export function weekdayHeads(
  days: readonly string[],
  locale?: string,
): string[] {
  const names = (weekday: "short" | "narrow") =>
    days
      .slice(0, 7)
      .map((day) =>
        new Intl.DateTimeFormat(locale, { weekday, timeZone: "UTC" }).format(
          atUtc(day),
        ),
      );
  const two = names("short").map((name) => name.slice(0, 2));
  return new Set(two).size === 7 ? two : names("narrow");
}

// Right-to-left languages write a number's sign with marks nobody types.
const MARKS = /[\u061c\u200e\u200f\u2066-\u2069]/g;

/** The number typed in the person's format, in the form the core reads. */
export function parseNumber(text: string, locale?: string): string | null {
  const typed = text.replace(MARKS, "").trim().replace("\u2212", "-");
  if (!typed) return null;
  const parts = new Intl.NumberFormat(locale, {
    numberingSystem: STORED_DAYS.numberingSystem,
  }).formatToParts(12345.6);
  const part = (type: string) =>
    parts.find((found) => found.type === type)?.value ?? "";
  const group = `[${part("group").replace(/\s/g, "\\s")}]`;
  const point = `[${part("decimal")}]`;
  const grouped = new RegExp(
    `^[+-]?(?:\\d{1,3}(?:(?:${group}\\d{2,3})*${group}\\d{3})?|\\d+)(?:${point}\\d*)?$`,
  );
  if (!grouped.test(typed)) return typed;
  return typed
    .replace(new RegExp(group, "g"), "")
    .replace(new RegExp(point), ".");
}

export function fieldInputsForSubmit(
  fields: Record<string, FieldInput>,
  definitions: ReadonlyMap<string, ProjectField>,
): Record<string, FieldInput> {
  return Object.fromEntries(
    Object.entries(fields).map(([id, value]) => {
      if (typeof value !== "string") return [id, value];
      switch (definitions.get(id)?.type) {
        case "number":
          return [id, parseNumber(value)];
        case "link":
          return [id, withScheme(value.trim()) || null];
        default:
          return [id, value];
      }
    }),
  );
}
