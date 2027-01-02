/** Where the screens, section titles and notes of a Design's page stand. */
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import type { DesignNote } from "@/lib/api/bindings/DesignNote";
import { destinationsOf, lanesOf, OTHER_LANE } from "../design-model";

export type Rect = { x: number; y: number; width: number; height: number };
/** `above`: how far up the screen over it ends, which its name has to fit in. */
export type PlacedScreen = Rect & { id: string; above?: number };
export type PlacedTitle = {
  id: string;
  title: string;
  x: number;
  y: number;
  /** How far up the screen over it ends, and how far on the next title starts. */
  above?: number;
  across?: number;
};
export type PlacedNote = Rect & {
  id: string;
  text: string;
  /** The largest its letters get, as a factor: above it they leave the box. */
  fit: number;
  /** The height it may not pass: only where its place leaves it less. */
  room?: number;
  /** How far down the next screen stands, whose name it keeps clear. */
  under?: number;
  /** And the next title. */
  underTitle?: number;
};

const GAP = 80;
/** Between the rows of one section, and between sections, which have a title. */
export const ROW_GAP = 230;
const SECTION_GAP = 280;
const PER_ROW = 12;
/** A title's place above its first row. */
const TITLE_RISE = 20;

const NOTE_WIDTH = 390;

/** A note's letters keep their size on screen up to this factor. */
const LARGEST = 2.77;
/** The note's own sizes at a factor of one: canvas.css `.design-note`. */
const NOTE = { sides: 28, ends: 24, line: 18, letter: 6.5 };
/** Words wrap, so a box counts on fewer letters to a line than fit in one. */
const WRAPPED = 7.4;
/** Between a note and what stands beside or under it. */
const NOTE_CLEAR = 20;
/** What a section's title takes above its place. */
const TITLE_BAND = 200;
const TITLE_REACH = 900;

function noteHeight(
  text: string,
  width: number,
  factor: number,
  letter = NOTE.letter,
) {
  const across = Math.max(
    1,
    Math.floor((width - NOTE.sides * factor) / (letter * factor)),
  );
  const lines = text
    .split("\n")
    .reduce(
      (sum, line) => sum + Math.max(1, Math.ceil(line.length / across)),
      0,
    );
  return Math.round((NOTE.ends + NOTE.line * lines) * factor);
}

/** The largest factor at which the words fit a box. */
function noteFit(text: string, width: number, height: number) {
  let low = 0;
  let high = LARGEST;
  for (let step = 0; step < 12; step++) {
    const half = (low + high) / 2;
    if (noteHeight(text, width, half, WRAPPED) <= height) low = half;
    else high = half;
  }
  return Math.round(low * 100) / 100;
}

const noteAt = (note: DesignNote, x: number, y: number): PlacedNote => {
  const width = note.width ?? NOTE_WIDTH;
  return {
    id: note.id,
    text: note.text,
    x,
    y,
    width,
    height: noteHeight(note.text, width, LARGEST),
    fit: LARGEST,
  };
};

/**
 * A note that was placed keeps to the room its place leaves: it never lies over
 * a screen, another note or a section's title.
 */
function boxed(
  note: PlacedNote,
  screens: PlacedScreen[],
  titles: PlacedTitle[],
  notes: PlacedNote[],
): PlacedNote {
  const taken = [
    ...screens,
    ...notes.filter((other) => other.id !== note.id),
    ...titles.map(({ x, y }) => ({
      x,
      y: y - TITLE_BAND,
      width: TITLE_REACH,
      height: TITLE_BAND,
    })),
  ];
  let { width } = note;
  for (const each of taken)
    if (
      each.x > note.x &&
      each.x < note.x + width &&
      each.y <= note.y &&
      each.y + each.height > note.y
    )
      width = Math.max(each.x - note.x - NOTE_CLEAR, 160);
  let room = Infinity;
  for (const each of taken)
    if (
      each.y > note.y &&
      each.x < note.x + width &&
      each.x + each.width > note.x
    )
      room = Math.min(room, Math.max(each.y - note.y - NOTE_CLEAR, 40));
  if (noteHeight(note.text, width, LARGEST, WRAPPED) > room)
    return {
      ...note,
      width,
      height: room,
      room,
      fit: noteFit(note.text, width, room),
    };
  return width === note.width
    ? note
    : { ...note, width, height: noteHeight(note.text, width, LARGEST) };
}

/** Titles this near in height share a line. */
const SAME_LINE = 200;

const beside = (a: Rect, b: { x: number; width: number }) =>
  a.x < b.x + b.width && b.x < a.x + a.width;

/** The least of some distances, or none. */
const least = (distances: number[]) =>
  distances.length ? Math.min(...distances) : undefined;

/**
 * What stands between two rows gives way in one order: screens, their names,
 * section titles, notes. Each is told once how much room it has; the canvas only
 * compares that with its size on the glass at the zoom it is drawn at
 * (canvas.css).
 */
function roomed(
  screens: PlacedScreen[],
  titles: PlacedTitle[],
  notes: PlacedNote[],
) {
  return {
    screens: screens.map((screen) => {
      const above = least(
        screens
          .filter((other) => other.y < screen.y && beside(other, screen))
          .map((other) => screen.y - other.y - other.height),
      );
      return above === undefined ? screen : { ...screen, above };
    }),
    titles: titles.map((title) => {
      const across = least(
        titles
          .filter(
            (other) =>
              other.x > title.x && Math.abs(other.y - title.y) < SAME_LINE,
          )
          .map((other) => other.x - title.x),
      );
      const column = { x: title.x, width: across ?? Infinity };
      const above = least(
        screens
          .filter((screen) => screen.y < title.y && beside(screen, column))
          .map((screen) => title.y - screen.y - screen.height),
      );
      return {
        ...title,
        ...(above !== undefined && { above }),
        ...(across !== undefined && { across }),
      };
    }),
    notes: notes.map((note) => {
      const below = (y: number) => y > note.y;
      const under = least(
        screens
          .filter((screen) => below(screen.y) && beside(screen, note))
          .map((screen) => screen.y - note.y),
      );
      const underTitle = least(
        titles
          .filter(
            (title) =>
              below(title.y) &&
              beside(note, { x: title.x, width: TITLE_REACH }),
          )
          .map((title) => title.y - note.y),
      );
      return {
        ...note,
        ...(under !== undefined && { under }),
        ...(underTitle !== undefined && { underTitle }),
      };
    }),
  };
}

type Section = { title: string; ids: string[] };

/**
 * One page. What has a position stands there; everything else is arranged in rows
 * under all of it, so nothing that was placed is covered. A section is a row of
 * the screens it lists; without sections each flow is a row, then the rest.
 */
export function arrange(
  design: ArtifactDesign,
  page = design.pages[0]?.id ?? "",
) {
  const destinations = destinationsOf(design);
  const here = [...destinations.values()].filter((each) => each.page === page);
  const sections = design.sections.filter((each) => each.page === page);
  const pageNotes = design.notes.filter((each) => each.page === page);
  const screens: PlacedScreen[] = [];
  const titles: PlacedTitle[] = [];
  const notes: PlacedNote[] = [];
  /** Screens that stand somewhere already. */
  const stands = new Set<string>();

  for (const { id, position, screen } of here) {
    if (!position) continue;
    stands.add(id);
    screens.push({
      id,
      ...position,
      width: screen.width,
      height: screen.height,
    });
  }
  for (const { id, title, position } of sections)
    if (position) titles.push({ id, title, ...position });
  for (const note of pageNotes)
    if (note.position)
      notes.push(noteAt(note, note.position.x, note.position.y));

  /** Where the next row starts: under everything that is there. */
  const under = [
    ...[...screens, ...notes].map((r) => r.y + r.height + SECTION_GAP),
    ...titles.map((title) => title.y + TITLE_RISE),
  ];
  let floor = under.length ? Math.max(...under) : 0;
  const placedX = [...screens, ...notes, ...titles].map((each) => each.x);
  const left = placedX.length ? Math.min(...placedX) : 0;

  const row = (
    title: { id: string; title: string } | null,
    ids: string[],
    after: DesignNote[],
    start = left,
  ) => {
    const own = ids.filter((id) => {
      if (stands.has(id) || destinations.get(id)?.page !== page) return false;
      stands.add(id);
      return true;
    });
    if (!own.length && !after.length) return;
    let x = start;
    let y = floor;
    let tallest = 0;
    let inRow = 0;
    if (title?.title)
      titles.push({ id: title.id, title: title.title, x, y: y - TITLE_RISE });
    const next = (width: number, height: number) => {
      if (inRow === PER_ROW) {
        y += tallest + ROW_GAP;
        x = start;
        tallest = inRow = 0;
      }
      const at = { x, y };
      x += width + GAP;
      tallest = Math.max(tallest, height);
      inRow += 1;
      return at;
    };
    for (const id of own) {
      const { width, height } = destinations.get(id)!.screen;
      screens.push({ id, ...next(width, height), width, height });
    }
    for (const note of after) {
      const { width, height } = noteAt(note, 0, 0);
      const at = next(width, height);
      notes.push(noteAt(note, at.x, at.y));
    }
    floor = y + tallest + SECTION_GAP;
  };

  const loose = pageNotes.filter(
    (note) => !note.position && !sections.some(({ id }) => id === note.section),
  );
  if (sections.length) {
    for (const section of sections) {
      const after = pageNotes.filter(
        (note) => !note.position && note.section === section.id,
      );
      // A placed title stands already; its row is under everything.
      if (section.position)
        row(null, section.screens, after, section.position.x);
      else row(section, section.screens, after);
    }
    row(
      { id: OTHER_LANE, title: "Other" },
      here.map((each) => each.id),
      [],
    );
  } else if (design.flows.length) {
    for (const lane of lanesOf(design)) row(lane, lane.steps, []);
  } else
    row(
      null,
      here.map((each) => each.id),
      [],
    );
  row(null, [], loose);

  const placed = new Set(
    pageNotes.flatMap((note) => (note.position ? [note.id] : [])),
  );

  return {
    ...roomed(
      screens,
      titles,
      notes.map((note) =>
        placed.has(note.id) ? boxed(note, screens, titles, notes) : note,
      ),
    ),
    sections: listed(design, page, screens, titles),
  };
}

/** By rows: what stands within half a screen's height is read left to right. */
function reading(rects: PlacedScreen[]) {
  const rows: PlacedScreen[][] = [];
  for (const rect of [...rects].sort((a, b) => a.y - b.y || a.x - b.x)) {
    const row = rows.at(-1);
    if (row && rect.y < row[0]!.y + row[0]!.height / 2) row.push(rect);
    else rows.push([rect]);
  }
  return rows.flatMap((row) => row.sort((a, b) => a.x - b.x));
}

/**
 * The order and grouping the list of screens, the keys and Play without a flow
 * use: sections from top to bottom, each read in rows, then the rest.
 */
function listed(
  design: ArtifactDesign,
  page: string,
  screens: PlacedScreen[],
  titles: PlacedTitle[],
): Section[] {
  const sections = design.sections.filter((each) => each.page === page);
  const groups = sections.length
    ? sections.map((section) => ({
        title: section.title,
        ids: section.screens,
        top: titles.find((title) => title.id === section.id)?.y,
      }))
    : design.flows.length
      ? lanesOf(design).map((lane) => ({
          title: lane.title,
          ids: lane.steps,
          top: undefined,
        }))
      : [];
  const taken = new Set<string>();
  const rects = new Map(screens.map((each) => [each.id, each]));
  const members = groups.map((group) => {
    // A flow may show a screen twice; it is listed once.
    const ids = [...new Set(group.ids)].filter(
      (id) => rects.has(id) && !taken.has(id),
    );
    for (const id of ids) taken.add(id);
    return { ...group, rects: ids.map((id) => rects.get(id)!) };
  });
  // A placed title that lists nothing names what stands under it.
  const destinations = destinationsOf(design);
  const naming = sections.filter(
    (section) => section.position && !section.screens.length,
  );
  for (const rect of screens) {
    if (taken.has(rect.id) || !destinations.get(rect.id)?.position) continue;
    const above = naming
      .filter(
        ({ position }) =>
          position!.y <= rect.y && position!.x <= rect.x + rect.width / 2,
      )
      .sort((a, b) => a.position!.y - b.position!.y)
      .at(-1);
    if (!above) continue;
    members[sections.indexOf(above)]!.rects.push(rect);
    taken.add(rect.id);
  }
  const top = (group: (typeof members)[number]) =>
    Math.min(group.top ?? Infinity, ...group.rects.map((r) => r.y));
  const named = members
    .filter((group) => group.rects.length)
    .sort((a, b) => (sections.length ? top(a) - top(b) : 0))
    .map((group) => ({
      title: group.title,
      // A flow is read in its own order.
      ids: (sections.length ? reading(group.rects) : group.rects).map(
        (r) => r.id,
      ),
    }));
  const rest = reading(screens.filter((each) => !taken.has(each.id)));
  if (rest.length)
    named.push({
      title: sections.length ? "Other" : "",
      ids: rest.map((r) => r.id),
    });
  return named;
}
