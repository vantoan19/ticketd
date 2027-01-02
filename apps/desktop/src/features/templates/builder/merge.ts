/**
 * Two people can change a draft: you and its Chat. These join their changes and
 * list them, on the draft's file, by the names its parts have.
 */
export type Json =
  string | number | boolean | null | Json[] | { [key: string]: Json };
type Obj = { [key: string]: Json };

const isObject = (value: Json | undefined): value is Obj =>
  typeof value === "object" && value !== null && !Array.isArray(value);

export function equal(a: Json | undefined, b: Json | undefined): boolean {
  if (a === b) return true;
  if (Array.isArray(a))
    return (
      Array.isArray(b) &&
      a.length === b.length &&
      a.every((one, index) => equal(one, b[index]))
    );
  if (!isObject(a) || !isObject(b)) return false;
  const keys = Object.keys(a);
  return (
    keys.length === Object.keys(b).length &&
    keys.every((key) => equal(a[key], b[key]))
  );
}

/** What an entry of a list is known by: its name, its title, or itself. */
function keyOf(entry: Json): string | null {
  const name =
    typeof entry === "string"
      ? entry
      : isObject(entry)
        ? (entry.name ?? entry.title)
        : null;
  return typeof name === "string" ? name.trim().toLowerCase() : null;
}

/** The list by those names; null when two entries cannot be told apart. */
function named(list: Json[]): Map<string, Json> | null {
  const map = new Map<string, Json>();
  for (const entry of list) {
    const key = keyOf(entry);
    if (key === null || map.has(key)) return null;
    map.set(key, entry);
  }
  return map;
}

/**
 * `target` with the change from `from` to `to` made in it too. Where both
 * changed the same thing, `to` wins. `revive` brings back a part that `target`
 * removed and `to` changed.
 */
export function carry(
  target: Json,
  from: Json,
  to: Json,
  revive: boolean,
): Json {
  if (equal(from, to)) return target;
  if (equal(target, from)) return to;
  if (isObject(target) && isObject(from) && isObject(to)) {
    const out: Obj = {};
    const keys = new Set([...Object.keys(target), ...Object.keys(to)]);
    for (const key of keys) {
      const value = part(target[key], from[key], to[key], revive);
      if (value !== undefined) out[key] = value;
    }
    return out;
  }
  if (Array.isArray(target) && Array.isArray(from) && Array.isArray(to)) {
    const [mine, was, next] = [named(target), named(from), named(to)];
    if (mine && was && next) return carryList(mine, was, next, revive);
  }
  return to;
}

function part(
  target: Json | undefined,
  from: Json | undefined,
  to: Json | undefined,
  revive: boolean,
): Json | undefined {
  if (to === undefined) return from === undefined ? target : undefined;
  if (target === undefined) {
    if (from === undefined) return to;
    return revive && !equal(from, to) ? to : undefined;
  }
  if (from !== undefined) return carry(target, from, to, revive);
  // Both added it.
  if (Array.isArray(target) && Array.isArray(to))
    return carry(target, [], to, revive);
  if (isObject(target) && isObject(to)) return carry(target, {}, to, revive);
  return to;
}

function carryList(
  target: Map<string, Json>,
  from: Map<string, Json>,
  to: Map<string, Json>,
  revive: boolean,
): Json[] {
  const out = new Map<string, Json>();
  for (const key of new Set([...target.keys(), ...to.keys()])) {
    const value = part(target.get(key), from.get(key), to.get(key), revive);
    if (value !== undefined) out.set(key, value);
  }
  // A new part goes after the one it follows in `to`.
  const order = [...target.keys()].filter((key) => out.has(key));
  const incoming = [...to.keys()];
  incoming.forEach((key, at) => {
    if (!out.has(key) || order.includes(key)) return;
    const before = incoming
      .slice(0, at)
      .reverse()
      .find((one) => order.includes(one));
    order.splice(before ? order.indexOf(before) + 1 : 0, 0, key);
  });
  return (reordered(from, to) ? inOrderOf(order, incoming) : order).map((key) =>
    out.get(key)!,
  );
}

/** Whether the parts both lists have come in another order. */
function reordered(from: Map<string, Json>, to: Map<string, Json>) {
  const a = [...from.keys()].filter((key) => to.has(key));
  const b = [...to.keys()].filter((key) => from.has(key));
  return a.some((key, index) => key !== b[index]);
}

/** `keys` in the order of `like`; what `like` does not have stays at the end. */
function inOrderOf(keys: string[], like: string[]) {
  const at = (key: string) => {
    const index = like.indexOf(key);
    return index < 0 ? like.length : index;
  };
  return [...keys].sort((a, b) => at(a) - at(b));
}

/* Listing the changes, for the person to keep or take back one by one. */

/** A key of an object, or the name of an entry of a list. */
type Segment = { key: string } | { entry: string };

export type Change = {
  id: string;
  /** Such as "Bug · Environment": the part, after what it belongs to. */
  label: string;
  group?: string;
  name: string;
  kind: Kind;
  path: Segment[];
  /** Further places the same change stands, kept or taken back with it. */
  also?: Segment[][];
  /** Only the order of a list changed. */
  order?: boolean;
};

export type Kind =
  | "type"
  | "workflow"
  | "step"
  | "field"
  | "tag"
  | "instruction"
  | "agent"
  | "example"
  | "other";

const KINDS: Record<string, Kind> = {
  types: "type",
  workflows: "workflow",
  fields: "field",
  tags: "tag",
  instructions: "instruction",
  agents: "agent",
  examples: "example",
};

const LISTS = new Set([
  "types",
  "workflows",
  "fields",
  "tags",
  "instructions",
  "agents",
  "examples",
]);

/** A part's name as it is written, for its label. */
const nameOf = (entry: Json) =>
  typeof entry === "string"
    ? entry
    : isObject(entry)
      ? String(entry.name ?? entry.title)
      : "";

const words = (key: string) => {
  const text = key.replaceAll("_", " ");
  return text.charAt(0).toUpperCase() + text.slice(1);
};

export function changesBetween(before: Json, after: Json): Change[] {
  const out: Change[] = [];
  const add = (
    kind: Kind,
    group: string | undefined,
    name: string,
    path: Segment[],
    order?: boolean,
  ) =>
    out.push({
      id: JSON.stringify([path, !!order]),
      label: group ? `${group} · ${name}` : name,
      name,
      kind,
      path,
      ...(group && { group }),
      ...(order && { order }),
    });
  const was = before as Obj;
  const now = after as Obj;

  /** One change for each entry added or taken out, and what `inside` finds. */
  function list(
    a: Json | undefined,
    b: Json | undefined,
    path: Segment[],
    title: string,
    kind: Kind,
    group?: string,
    inside?: (a: Obj, b: Obj, path: Segment[], name: string) => void,
  ) {
    const from = named((a as Json[] | undefined) ?? []);
    const to = named((b as Json[] | undefined) ?? []);
    if (!from || !to) {
      if (!equal(a, b)) add(kind, group, title, path);
      return;
    }
    for (const key of new Set([...to.keys(), ...from.keys()])) {
      const [x, y] = [from.get(key), to.get(key)];
      if (equal(x, y)) continue;
      const here = [...path, { entry: key }];
      const name = nameOf((y ?? x)!);
      if (inside && isObject(x) && isObject(y)) inside(x, y, here, name);
      else add(kind, group, name, here);
    }
    if (reordered(from, to)) add(kind, group, `Order of ${title}`, path, true);
  }

  const properties = (a: Obj, b: Obj) =>
    [...new Set([...Object.keys(b), ...Object.keys(a)])].filter(
      (key) => !equal(a[key], b[key]),
    );

  /** Each property of a part is a change of its own. */
  const each =
    (kind: Kind, inner?: Record<string, Kind>) =>
    (a: Obj, b: Obj, here: Segment[], name: string) => {
      for (const key of properties(a, b)) {
        const at = [...here, { key }];
        const entry = inner?.[key];
        if (entry === "field" && kind === "example") {
          const [x, y] = [(a[key] ?? {}) as Obj, (b[key] ?? {}) as Obj];
          for (const field of properties(x, y))
            add("example", name, field, [...at, { key: field }]);
        } else if (entry)
          list(a[key], b[key], at, words(key).toLowerCase(), entry, name);
        else add(kind, name, words(key), at);
      }
    };

  for (const key of properties(was, now)) {
    const path = [{ key }];
    if (!LISTS.has(key)) {
      add("other", undefined, words(key), path);
      continue;
    }
    const kind = KINDS[key]!;
    list(
      was[key],
      now[key],
      path,
      words(key).toLowerCase(),
      kind,
      undefined,
      key === "types"
        ? each(kind, { fields: "field" })
        : key === "workflows"
          ? each(kind, { steps: "step" })
          : key === "examples"
            ? each(kind, { fields: "field" })
            : undefined,
    );
  }
  return oneRowEach(out, before, after);
}

/** A segment's name, whether it is a key or an entry. */
const at = (segment: Segment | undefined) =>
  !segment ? "" : "key" in segment ? segment.key : segment.entry;

/**
 * A field added to the draft and its place on a type are one change to a person,
 * and so is a new type with the Workflow it brings.
 */
function oneRowEach(changes: Change[], before: Json, after: Json): Change[] {
  const gone = new Set<Change>();
  const isNew = (change: Change) =>
    (valueAt(before, change.path) === undefined) !==
    (valueAt(after, change.path) === undefined);
  const whole = (section: string) =>
    changes.filter(
      (one) => one.path.length === 2 && at(one.path[0]) === section,
    );
  const join = (into: Change, part: Change) => {
    (into.also ??= []).push(part.path, ...(part.also ?? []));
    gone.add(part);
  };

  for (const field of whole("fields").filter(isNew)) {
    const name = at(field.path[1]);
    const places = changes.filter(
      (one) =>
        !gone.has(one) &&
        one.kind === "field" &&
        one.path.length === 4 &&
        at(one.path[0]) === "types" &&
        at(one.path[3]).trim().toLowerCase() === name,
    );
    const first = places[0];
    if (!first) continue;
    first.group = places.map((one) => one.group).join(", ");
    first.label = `${first.group} · ${first.name}`;
    for (const part of places.slice(1)) join(first, part);
    join(first, field);
    for (const example of changes)
      if (
        example.kind === "example" &&
        example.path.length === 4 &&
        at(example.path[3]).toLowerCase() === name
      )
        join(first, example);
  }
  for (const type of whole("types").filter(isNew)) {
    const entry = (valueAt(after, type.path) ??
      valueAt(before, type.path)) as Obj;
    const follows = String(entry.workflow ?? "").toLowerCase();
    for (const workflow of whole("workflows").filter(isNew))
      if (at(workflow.path[1]) === follows) join(type, workflow);
  }
  return changes.filter((one) => !gone.has(one));
}

export function valueAt(doc: Json, path: Segment[]): Json | undefined {
  let value: Json | undefined = doc;
  for (const segment of path) {
    if ("key" in segment)
      value = isObject(value) ? value[segment.key] : undefined;
    else
      value = Array.isArray(value)
        ? value.find((one) => keyOf(one) === segment.entry)
        : undefined;
  }
  return value;
}

/** `target` with this one change made as `source` has it. */
export function takeFrom(target: Json, source: Json, change: Change): Json {
  return (change.also ?? []).reduce(
    (into, path) => takeOne(into, source, { ...change, path, order: false }),
    takeOne(target, source, change),
  );
}

function takeOne(target: Json, source: Json, change: Change): Json {
  const out = structuredClone(target);
  const set = (into: Json, from: Json | undefined, at: number): Json => {
    const segment = change.path[at];
    if (!segment) {
      if (!change.order) return structuredClone(from!);
      const like = ((from as Json[]) ?? []).map((one) => keyOf(one)!);
      const list = (into as Json[]) ?? [];
      const order = inOrderOf(
        list.map((one) => keyOf(one)!),
        like,
      );
      return order.map((key) => list.find((one) => keyOf(one) === key)!);
    }
    const last = at === change.path.length - 1 && !change.order;
    if ("key" in segment) {
      const object = (isObject(into) ? into : {}) as Obj;
      const next = isObject(from) ? from[segment.key] : undefined;
      if (last && next === undefined) delete object[segment.key];
      else object[segment.key] = set(object[segment.key]!, next, at + 1);
      return object;
    }
    const list = Array.isArray(into) ? into : [];
    const items = Array.isArray(from) ? from : [];
    const index = list.findIndex((one) => keyOf(one) === segment.entry);
    const there = items.findIndex((one) => keyOf(one) === segment.entry);
    if (last && there < 0) {
      if (index >= 0) list.splice(index, 1);
    } else if (index >= 0)
      list[index] = set(list[index]!, items[there], at + 1);
    else if (there >= 0) {
      // Back where it was: after the part it followed.
      const before = items
        .slice(0, there)
        .reverse()
        .map(keyOf)
        .find((key) => list.some((one) => keyOf(one) === key));
      list.splice(
        before === undefined
          ? 0
          : list.findIndex((one) => keyOf(one) === before) + 1,
        0,
        structuredClone(items[there]!),
      );
    }
    return list;
  };
  return set(out, source, 0);
}
