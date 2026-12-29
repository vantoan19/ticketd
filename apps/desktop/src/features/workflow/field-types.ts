/** The eight types a field can have, and what a ticket without a value shows in their place. */
import type { FieldOption, FieldType } from "@/lib/api/client";

export const TYPE_LABELS: Record<FieldType, string> = {
  text: "Text",
  number: "Number",
  date: "Date",
  link: "Link",
  checkbox: "Checkbox",
  single: "Single choice",
  multiple: "Multiple choice",
  agent: "Agent",
};
export const TYPES = Object.keys(TYPE_LABELS) as FieldType[];

export const isChoice = (type: FieldType) =>
  type === "single" || type === "multiple";

export const EXAMPLES: Record<string, string | number | boolean> = {
  text: "Paper you can feel",
  number: 450,
  date: "2026-12-10",
  link: "https://docs.example/brief",
  checkbox: true,
};

const option = (name: string, color: FieldOption["color"]) => ({
  id: name,
  name,
  color,
});
/** The sample value on each tile. */
export const TILES = {
  ...EXAMPLES,
  link: "https://docs.example",
  single: option("Newsletter", "purple"),
  multiple: [option("print", "yellow"), option("art", "teal")],
};

/** The label of a new field, numbered until the Project has no other of the name. */
export function freeName(label: string, names: readonly string[]) {
  const taken = new Set(names.map((name) => name.toLowerCase()));
  let name = label;
  for (let n = 2; taken.has(name.toLowerCase()); n += 1) name = `${label} ${n}`;
  return name;
}
