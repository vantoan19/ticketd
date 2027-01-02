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
  ticket_type?: { id: string } | undefined;
  fields?: readonly FieldValue[] | undefined;
  assigned_agent?: unknown;
};

/** A placement asks for all tickets, a registered type, or a legacy Type tag. */
export function fieldAskedBy(
  field: Pick<ProjectField, "types">,
  ticket: Pick<Held, "ticket_type" | "tags">,
) {
  return (
    !field.types.length ||
    field.types.some(
      (type) => type === ticket.ticket_type?.id || ticket.tags.includes(type),
    )
  );
}

export function fieldOffered(
  field: Pick<ProjectField, "types" | "on_cards">,
  ticket: Pick<Held, "ticket_type" | "tags">,
  holdsValue: boolean,
) {
  return fieldAskedBy(field, ticket) || field.on_cards || holdsValue;
}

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
  const offered = fields.filter((field) =>
    fieldOffered(field, ticket, has(field)),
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
