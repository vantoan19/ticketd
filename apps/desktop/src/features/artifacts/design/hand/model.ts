/** What the edits by hand say, apart from any screen. */
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import type { DesignEdit } from "@/lib/api/design-hand";
import { destinationsOf } from "../design-model";
import type { arrange, Rect } from "../canvas/arrange";

export type Point = { x: number; y: number };
export type Thing = Extract<DesignEdit, { kind: "move" }>["thing"];

/** The steps of a person that are in effect, each one or more edits. */
export type Steps = readonly (readonly DesignEdit[])[];

function change<T extends { id: string }>(
  list: T[],
  id: string,
  value: (entry: T) => Partial<T>,
) {
  return list.map((entry) =>
    entry.id === id ? { ...entry, ...value(entry) } : entry,
  );
}

function apply(design: ArtifactDesign, edit: DesignEdit): ArtifactDesign {
  const { screens, states, sections, notes } = design;
  switch (edit.kind) {
    case "move": {
      const position = () => ({ position: edit.to });
      if (edit.thing === "section")
        return { ...design, sections: change(sections, edit.id, position) };
      if (edit.thing === "note")
        return { ...design, notes: change(notes, edit.id, position) };
      return {
        ...design,
        screens: change(screens, edit.id, position),
        states: change(states, edit.id, position),
      };
    }
    case "section_title":
      return {
        ...design,
        sections: change(sections, edit.id, () => ({ title: edit.to })),
      };
    case "note_text":
      return {
        ...design,
        notes: change(notes, edit.id, () => ({ text: edit.to })),
      };
    case "add_section":
      return {
        ...design,
        sections: [
          ...sections,
          {
            id: edit.id,
            title: edit.title,
            screens: [],
            page: edit.page,
            position: edit.position,
          },
        ],
      };
    case "add_note":
      return {
        ...design,
        notes: [
          ...notes,
          {
            id: edit.id,
            text: edit.text,
            width: null,
            page: edit.page,
            section: null,
            position: edit.position,
          },
        ],
      };
    case "remove_section":
      return {
        ...design,
        sections: sections.filter((each) => each.id !== edit.id),
        notes: notes.map((note) =>
          note.section === edit.id ? { ...note, section: null } : note,
        ),
      };
    case "remove_note":
      return { ...design, notes: notes.filter((each) => each.id !== edit.id) };
    // The words and values are in the screen's page, not in the list.
    case "text":
    case "value":
      return design;
  }
}

/** The Design with the draft on it: what the canvas shows. */
export const edited = (design: ArtifactDesign, steps: Steps) =>
  steps.flat().reduce(apply, design);

/** An ID that no section or note has: the one wished, if it is free. */
export function freeId(taken: { id: string }[], wished: string) {
  const usable = wished.replace(/[^A-Za-z0-9_-]/g, "-").slice(0, 56) || "other";
  let id = usable;
  for (let n = 2; taken.some((each) => each.id === id); n += 1)
    id = `${usable}-${n}`;
  return id;
}

/** The page as the list names it: nothing in a Design without pages. */
export const pageName = (design: ArtifactDesign, page: string) =>
  design.pages.length ? page : "";

/**
 * Writes the place of everything on a page that has none, so that nothing jumps
 * when one thing on it is placed. A title that only a flow gave becomes a
 * section: `titled` names it by the title's own ID.
 */
export function pinPage(
  design: ArtifactDesign,
  page: string,
  laid: Pick<ReturnType<typeof arrange>, "screens" | "titles" | "notes">,
) {
  const at = ({ x, y }: Point) => ({ x: Math.round(x), y: Math.round(y) });
  const destinations = destinationsOf(design);
  const edits: DesignEdit[] = [];
  const titled = new Map<string, string>();
  const move = (thing: Thing, id: string, to: Point) =>
    void edits.push({ kind: "move", thing, id, from: null, to: at(to) });
  for (const screen of laid.screens)
    if (!destinations.get(screen.id)?.position)
      move("screen", screen.id, screen);
  const added: { id: string }[] = [...design.sections];
  for (const title of laid.titles) {
    const section = design.sections.find((each) => each.id === title.id);
    if (section) {
      if (!section.position) move("section", section.id, title);
      continue;
    }
    const id = freeId(added, title.id);
    added.push({ id });
    titled.set(title.id, id);
    edits.push({
      kind: "add_section",
      id,
      title: title.title,
      page: pageName(design, page),
      position: at(title),
    });
  }
  for (const note of laid.notes)
    if (!design.notes.find((each) => each.id === note.id)?.position)
      move("note", note.id, note);
  return { edits, titled };
}

function said(design: ArtifactDesign, edit: DesignEdit) {
  if (edit.kind === "move") {
    if (edit.thing === "section") return "Moved a section title";
    if (edit.thing === "note") return "Moved a note";
    return `Moved ${destinationsOf(design).get(edit.id)?.title ?? "a screen"}`;
  }
  if (edit.kind === "text") {
    // Every screen on the same page changes with it.
    const names = [...destinationsOf(design).values()]
      .filter((each) => each.location.file === edit.file)
      .map((each) => each.title);
    return `Changed a text on ${names.join(", ") || "a screen"}`;
  }
  if (edit.kind === "value") {
    const control = design.controls.find(
      (each) =>
        each.screen === edit.screen && each.variable === edit.variable,
    );
    if (!control) return "Changed a value";
    return `Changed the ${control.part} ${control.title.toLowerCase()}`;
  }
  return {
    section_title: "Changed a section title",
    note_text: "Changed a note",
    add_section: "Added a section title",
    add_note: "Added a note",
    remove_section: "Removed a section title",
    remove_note: "Removed a note",
  }[edit.kind];
}

/**
 * One line on what the steps did. A step's last edit is what the person did; the
 * ones before it only wrote down where things already stood.
 */
export function drafted(design: ArtifactDesign, steps: Steps) {
  const last = steps.flatMap((step) => step.slice(-1));
  const all = [...new Set(last.map((edit) => said(design, edit)))];
  if (all.length > 2) return `${all.length} changes by hand`;
  return all
    .map((words, index) =>
      index ? words[0]!.toLowerCase() + words.slice(1) : words,
    )
    .join(", ");
}

/** Between screens side by side, as the canvas arranges them. */
const GAP = 80;
/** How near on the glass an edge has to be to catch. */
const CATCH = 10;

/** Lines up with another screen's edge, or stands a gap to the right of it. */
export function snap(at: Point, others: readonly Rect[], zoom: number) {
  const near = CATCH / zoom;
  let { x, y } = at;
  for (const other of others) {
    if (Math.abs(other.x - x) < near) x = other.x;
    if (Math.abs(other.y - y) < near) y = other.y;
    if (Math.abs(other.x + other.width + GAP - x) < near)
      x = other.x + other.width + GAP;
  }
  return { x: Math.round(x), y: Math.round(y) };
}
