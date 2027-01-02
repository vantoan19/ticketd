/** What a part of a draft was and is now, said as the app says it. */
import { appName } from "../choice";
import { equal, type Change, type Json } from "./merge";

type Obj = { [key: string]: Json };
const isObject = (value: Json | undefined): value is Obj =>
  typeof value === "object" && value !== null && !Array.isArray(value);
const text = (value: Json | undefined) =>
  typeof value === "string" ? value : "";

const ACCESS: Record<string, string> = {
  read: "reads only",
  check: "runs checks",
  edit: "edits files",
};

/** Who does a step: "Folio, starts by itself, runs checks". */
export function who(value: Json | undefined): string {
  if (value === "you") return "You";
  if (value === "holder") return "Whoever has it";
  if (value === "nobody" || value === undefined) return "Nobody";
  if (!isObject(value)) return text(value);
  return [
    text(value.agent),
    value.starts === "automatic" ? "starts by itself" : "starts by hand",
    ACCESS[text(value.access) || "read"],
  ].join(", ");
}

const FIELD_TYPES: Record<string, string> = {
  text: "Text",
  number: "Number",
  date: "Date",
  checkbox: "Checkbox",
  single: "One choice",
  multi: "Several choices",
  link: "Link",
};

const NAMES: Record<string, string> = {
  about: "About",
  says: "What the Agent is told",
  body: "Text",
  instructions: "Instructions",
  starting_description: "Description",
  read_for: "Read for",
  one_of: "One of",
  runs_with: "Runs with",
  role: "Role",
  name: "Name",
  kind: "Kind",
  color: "Color",
  icon: "Icon",
  picture: "Face",
  agent: "Agent",
  workflow: "Follows",
  type: "Type",
  title: "Title",
  options: "Choices",
  on_cards: "On cards",
  start: "Tickets start here",
  default: "Default step",
  always_asks: "Always asks you",
  only_outcomes: "Only moves where its outcomes lead",
  who: "Who does it",
};

/** Texts a person reads as writing, shown as what changed in them. */
const PROSE = new Set([
  "about",
  "says",
  "body",
  "instructions",
  "starting_description",
]);

const capital = (value: string) =>
  value.charAt(0).toUpperCase() + value.slice(1);

const plural = (count: number, word: string) =>
  `${count} ${word}${count === 1 ? "" : "s"}`;

/** One value of a property in words. */
function say(key: string, value: Json | undefined): string {
  if (value === undefined) return "";
  if (key === "who") return who(value);
  if (key === "runs_with") return appName(text(value));
  if (key === "type") return FIELD_TYPES[text(value)] ?? capital(text(value));
  if (key === "color" || key === "icon") return capital(text(value));
  if (key === "picture") return "A face";
  if (typeof value === "boolean") return value ? "Yes" : "No";
  if (Array.isArray(value)) return value.map((one) => say(key, one)).join(", ");
  if (isObject(value))
    return "name" in value ? text(value.name) : Object.keys(value).join(", ");
  return String(value);
}

/** A whole part, as one line: a field by its choices, a step by who does it. */
function part(change: Change, value: Json): string {
  if (!isObject(value)) return say(change.name, value);
  switch (change.kind) {
    case "field":
      return isObject(value.options)
        ? Object.keys(value.options).join(", ")
        : (FIELD_TYPES[text(value.type)] ?? "Field");
    case "step":
      return who(value.who);
    case "type":
      return value.workflow ? `Follows ${text(value.workflow)}` : "Ticket type";
    case "workflow":
      return plural((value.steps as Json[] | undefined)?.length ?? 0, "step");
    case "agent":
      return [text(value.role), appName(text(value.runs_with))]
        .filter(Boolean)
        .join(", ");
    case "instruction":
      return text(value.body) || "Empty";
    case "tag":
      return say("color", value.color) || "Tag";
    default:
      return text(value.title ?? value.name);
  }
}

export type Line =
  /** Writing that changed: kept words plain, the rest marked. */
  | { kind: "text"; title?: string; before: string; after: string }
  /** A value before and in the draft. */
  | { kind: "value"; title?: string; before: string; after: string };

/** Where a step's outcomes lead, such as "Passed to Done". */
function outcomes(step: Obj) {
  return ["on", "back", "pause", "end"].flatMap((way) =>
    Object.entries((step[way] ?? {}) as Obj).map(
      ([name, to]) => `${name} to ${text(to)}`,
    ),
  );
}

/** What one property says: who does a step also says what they are told. */
function propertyLines(
  key: string,
  was: Json | undefined,
  now: Json | undefined,
  title?: string,
): Line[] {
  const [before, after] = [say(key, was), say(key, now)];
  const found: Line[] =
    before === after
      ? []
      : [
          {
            kind: PROSE.has(key) ? "text" : "value",
            ...(title && { title }),
            before,
            after,
          },
        ];
  if (key !== "who") return found;
  const told = (value: Json | undefined) =>
    isObject(value) ? text(value.says) : "";
  const [from, to] = [told(was), told(now)];
  if (from !== to) found.push({ kind: "text", before: from, after: to });
  return found;
}

/** What one change says. `was` and `now` are the values at its place. */
export function lines(
  change: Change,
  was: Json | undefined,
  now: Json | undefined,
  /** The field's own entry, when the change is a field's place on a type. */
  field?: [Json | undefined, Json | undefined],
): Line[] {
  if (change.order)
    return [{ kind: "value", before: "", after: "In another order" }];
  const last = change.path.at(-1)!;
  const key = "key" in last ? last.key : "";
  const values = change.kind === "example" && change.path.length === 4;
  if (field) {
    const [x, y] = field;
    return [
      {
        kind: "value",
        before: x === undefined ? "" : part(change, x),
        after: y === undefined ? "" : part(change, y),
      },
    ];
  }
  if (key && !values) return propertyLines(key, was, now);
  if (values) return propertyLines("value", was, now);
  if (!isObject(was) || !isObject(now))
    return [
      {
        kind: "value",
        before: was === undefined ? "" : part(change, was),
        after: now === undefined ? "" : part(change, now),
      },
    ];
  const found = [...new Set([...Object.keys(was), ...Object.keys(now)])]
    .filter(
      (one) =>
        !equal(was[one], now[one]) &&
        !["on", "back", "pause", "end"].includes(one),
    )
    .flatMap((one) =>
      propertyLines(
        one,
        was[one],
        now[one],
        // These say themselves.
        ["who", "says", "body"].includes(one)
          ? undefined
          : (NAMES[one] ?? capital(one)),
      ),
    );
  const [from, to] = [outcomes(was), outcomes(now)];
  if (!equal(from, to))
    found.push({
      kind: "value",
      title: "Outcomes",
      before: from.join(", "),
      after: to.join(", "),
    });
  return found;
}
