export type ExactField = { label: string; value: string };

/** Wire names that read better as what they hold. */
const LABELS: Record<string, string> = {
  old_str: "Old text",
  new_str: "New text",
  "parent page_id": "Inside",
  "parent data_source_id": "Inside",
  "issue id": "Issue ID",
  "state name": "Status",
  "targetStatus name": "Status",
  "fields id": "Field",
  "edits localId": "Block",
  "team id": "Team ID",
  "team key": "Team",
};

/** "allow_deleting_content" and "issueId" as "Allow deleting content" and "Issue ID". */
function words(key: string): string {
  const text = key
    .replace(/([a-z\d])([A-Z])/g, "$1 $2")
    .replace(/[_-]+/g, " ")
    .toLowerCase()
    .replace(/\bid\b/g, "ID")
    .replace(/\burl\b/g, "URL");
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** Text stands as it is, in quotes only when it could be read as a number or a list. */
function spelled(value: unknown): string {
  if (typeof value !== "string") return JSON.stringify(value);
  if (value) {
    try {
      JSON.parse(value);
    } catch {
      return value;
    }
  }
  return JSON.stringify(value);
}

const nested = (value: unknown): value is object =>
  typeof value === "object" &&
  value !== null &&
  (Array.isArray(value)
    ? value.some((entry) => typeof entry === "object" && entry !== null)
    : Object.keys(value).length > 0);

/**
 * Every value of a JSON object as a labelled field, its title first. Undefined when
 * the text is not an object, or when parsing it would change a value.
 */
export function exactFields(exact: string): ExactField[] | undefined {
  let input: unknown;
  try {
    input = JSON.parse(exact);
  } catch {
    return undefined;
  }
  // A large number, for example, would lose digits.
  if (
    !nested(input) ||
    (JSON.stringify(input) !== exact &&
      JSON.stringify(input, null, 2) !== exact)
  )
    return undefined;
  const found: { keys: string[]; place: string; value: string }[] = [];
  const walk = (value: object, keys: string[], place: string) => {
    for (const [key, entry] of Object.entries(value) as [string, unknown][]) {
      const listed = Array.isArray(value);
      const path = listed ? keys : [...keys, key];
      const nth =
        listed && value.length > 1 ? `${place} ${Number(key) + 1}` : place;
      if (nested(entry)) walk(entry, path, nth);
      else found.push({ keys: path, place: nth, value: spelled(entry) });
    }
  };
  walk(input, [], "");
  const short = found.map(({ keys, place }) => {
    const key = keys.at(-1) ?? "";
    return (LABELS[keys.join(" ")] ?? LABELS[key] ?? words(key)) + place;
  });
  return found
    .map(({ keys, place, value }, index) => ({
      label:
        short.indexOf(short[index]!) === short.lastIndexOf(short[index]!)
          ? short[index]!
          : words(keys.join(" ")) + place,
      value,
    }))
    .sort((a, b) => Number(b.label === "Title") - Number(a.label === "Title"));
}

/**
 * The field that names what an action is about: "Job" or "Job ID" for "change a job".
 * Undefined when several do, or when it is too long for one line.
 */
export function namedItem(
  exact: string,
  action: string,
): ExactField | undefined {
  const fields = exactFields(exact) ?? [];
  const named = fields.filter(({ label }) =>
    action
      .toLowerCase()
      .endsWith(` ${label.toLowerCase().replace(/(?<=.) id$/, "")}`),
  );
  return fields.length > 1 &&
    named.length === 1 &&
    /^.{1,40}$/u.test(named[0]!.value)
    ? named[0]
    : undefined;
}
