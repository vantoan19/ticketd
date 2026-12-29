// What the app shows of a Project's fields: which rows and card values, and how a value
// reads and is typed. The core checks and stores every value.
import type {
  FieldValue,
  ProjectField,
  ProjectFieldOverride,
} from "@/lib/api/client";

/** A calendar day is read and written at UTC midnight, so no time zone moves it. */
const atUtc = (day: string) => new Date(`${day}T00:00:00Z`);
const isoDay = (date: Date) => date.toISOString().slice(0, 10);
const pad = (n: number) => String(n).padStart(2, "0");
/** How a day is stored, whatever the language counts in: the box reads back what it shows. */
export const STORED_DAYS = {
  calendar: "gregory",
  numberingSystem: "latn",
} as const;

/** Whether the text is a day as it is stored. Feb 30 is none. */
export function isDay(text: string): boolean {
  const date = atUtc(text);
  return !Number.isNaN(date.getTime()) && isoDay(date) === text;
}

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
    ...STORED_DAYS,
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

export function formatNumber(
  value: number,
  locale?: string,
  { grouping = true }: { grouping?: boolean } = {},
): string {
  return new Intl.NumberFormat(locale, {
    numberingSystem: STORED_DAYS.numberingSystem,
    maximumFractionDigits: 20,
    useGrouping: grouping,
  }).format(value);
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

/** An address typed without a scheme gets one; other text goes on as typed. */
export const withScheme = (text: string) =>
  /^[^\s/?#@:]+\.\p{L}[^\s/?#@:.]*(:\d+)?([/?#]\S*)?$/u.test(text)
    ? `https://${text}`
    : text;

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
  active = projects.find(({ id }) => id === ticket.project_id)?.fields,
  workspace: readonly ProjectField[] = [],
) {
  const values = (ticket.fields ?? []).filter(
    ({ id }) => !active?.some((field) => field.id === id),
  );
  // ponytail: the Project that has most of them; the history would say which it
  // left, if two Projects ever share the same fields.
  const count = (project: (typeof projects)[number]) =>
    values.filter(({ id }) => project.fields?.some((field) => field.id === id))
      .length;
  const source = [...projects].sort((a, b) => count(b) - count(a))[0];
  const fromWorkspace = values.filter(({ id }) =>
    workspace.some((item) => item.id === id),
  ).length;
  return {
    from: fromWorkspace
      ? fromWorkspace === values.length
        ? "Workspace"
        : "Workspace and other Projects"
      : source && count(source) > 0
        ? source.name
        : null,
    values,
  };
}

/** A Project adds its own fields and its Agent presentation to the Workspace defaults. */
export function withWorkspaceFields(
  workspace: ProjectField[],
  local: ProjectField[] = [],
  project = "Project",
  overrides: ProjectFieldOverride[] = [],
): ProjectField[] {
  if (!overrides.length) {
    if (workspace.length === 0) return local;
    if (local.length === 0) return workspace;
  }
  const placements = new Map(
    overrides.map((placement) => [placement.id, placement]),
  );
  const placed = (fields: ProjectField[]) =>
    placements.size === 0
      ? fields
      : fields.flatMap((field) => {
          const location = placements.get(field.id);
          if (!location) return [field];
          if (location.excluded) return [];
          return [
            {
              ...field,
              position: location.position ?? field.position,
              on_cards: location.on_cards ?? field.on_cards,
              types: location.types ?? field.types,
            },
          ];
        });
  const own = placed(local);
  const localIDs = new Set(own.map(({ id }) => id));
  const localAgent = own.some(({ type }) => type === "agent");
  const shared = placed(workspace).filter(
    ({ id, type }) => !localIDs.has(id) && !(localAgent && type === "agent"),
  );
  const names = (fields: ProjectField[]) =>
    new Set(fields.map(({ name }) => name.toLowerCase()));
  const labeled = (fields: ProjectField[], other: Set<string>, owner: string) =>
    fields.map((field) =>
      other.has(field.name.toLowerCase())
        ? { ...field, name: `${field.name} · ${owner}` }
        : field,
    );
  const effective = [
    ...labeled(shared, names(own), "Workspace"),
    ...labeled(own, names(shared), project),
  ];
  return overrides.some(({ position }) => position != null)
    ? effective.sort(
        (a, b) =>
          (a.position ?? Number.MAX_SAFE_INTEGER) -
            (b.position ?? Number.MAX_SAFE_INTEGER) ||
          (a.id < b.id ? -1 : a.id > b.id ? 1 : 0),
      )
    : effective;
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
    return held
      ? [held.name === field.name ? held : { ...held, name: field.name }]
      : [];
  });
}
