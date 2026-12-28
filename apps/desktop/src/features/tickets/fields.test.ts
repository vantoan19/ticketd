import { afterEach, describe, expect, test, vi } from "vitest";
import type { ProjectField } from "@/lib/api/client";
import {
  cardFields,
  fieldRows,
  formatDay,
  formatNumber,
  keptFields,
  localToday,
  monthDays,
  parseDay,
  parseNumber,
  weekStart,
} from "./fields";

const field = (id: string, more: Partial<ProjectField> = {}): ProjectField => ({
  id,
  name: id,
  type: "text",
  on_cards: false,
  types: [],
  options: [],
  ...more,
});
const value = (id: string, v: string) => ({
  id,
  name: id,
  type: "text" as const,
  value: v,
});
const ids = (fields: { id: string }[]) => fields.map(({ id }) => id);

describe("calendar days", () => {
  const zone = process.env.TZ;
  afterEach(() => {
    process.env.TZ = zone;
    vi.useRealTimers();
  });

  // West and east of UTC, on the last day of a month.
  test.each(["Pacific/Pago_Pago", "Pacific/Kiritimati"])(
    "a day is the same day in %s",
    (timeZone) => {
      process.env.TZ = timeZone;
      vi.useFakeTimers({ now: new Date(2026, 10, 30, 23, 59) });
      expect(localToday()).toBe("2026-11-30");
      expect(formatDay("2026-11-30", { locale: "en-US" })).toBe("Nov 30");
      const month = monthDays("2026-11", 0);
      expect(month[0]).toBe("2026-11-01");
      expect(month).toContain("2026-11-30");
      expect(month).toHaveLength(35);
      expect(parseDay("Nov 30", "en-US")).toBe("2026-11-30");
    },
  );

  test("a month starts its weeks where the locale does", () => {
    expect(weekStart("en-US")).toBe(0);
    expect(weekStart("de-DE")).toBe(1);
    expect(monthDays("2026-12", 0)[0]).toBe("2026-11-29");
    expect(monthDays("2026-12", 1)[0]).toBe("2026-11-30");
  });

  test.each([
    ["2026-12-04", "en-US", "2026-12-04"],
    ["Thu, Dec 10", "en-US", "2026-12-10"],
    ["4 December 2027", "en-US", "2027-12-04"],
    ["12/4/2026", "en-US", "2026-12-04"],
    ["4.12.2026", "de-DE", "2026-12-04"],
    ["  ", "en-US", null],
    // Never rolled over into another day: the core refuses these in its words.
    ["Feb 30", "en-US", "2026-02-30"],
    ["soon", "en-US", "soon"],
  ])("reads %j in %s", (text, locale, day) => {
    vi.useFakeTimers({ now: new Date(2026, 11, 2) });
    expect(parseDay(text, locale)).toBe(day);
  });

  test("another year is named", () => {
    vi.useFakeTimers({ now: new Date(2026, 11, 2) });
    expect(formatDay("2027-01-31", { locale: "en-US" })).toBe("Jan 31, 2027");
  });
});

test.each([
  ["1,200.5", "en-US", "1200.5"],
  ["1.200,5", "de-DE", "1200.5"],
  ["12.5", "de-DE", "12.5"],
  ["1,00,000", "en-IN", "100000"],
  // A comma that groups nothing is not silently dropped.
  ["1,5", "en-US", "1,5"],
  ["", "en-US", null],
])("the number %j typed in %s is saved as %j", (text, locale, saved) => {
  expect(parseNumber(text, locale)).toBe(saved);
});

test("a number shows in the person's format", () => {
  expect(formatNumber(1200.5, "de-DE")).toBe("1.200,5");
  expect(formatNumber(1200.5, "de-DE", { grouping: false })).toBe("1200,5");
});

describe("which rows show", () => {
  const fields = [
    field("filled"),
    field("card", { on_cards: true }),
    field("bug", { types: ["bug"] }),
    field("design", { types: ["design"] }),
    field("plain"),
    field("old", { types: ["design"] }),
    field("agent", { type: "agent" }),
  ];
  const ticket = {
    tags: ["bug"],
    fields: [value("filled", "a"), value("old", "kept")],
  };

  test("values, cards and this type show; the rest wait", () => {
    const rows = fieldRows(fields, ticket, { rail: true, all: false });
    expect(ids(rows.shown)).toEqual(["filled", "card", "bug", "old"]);
    // "plain" and the unassigned Agent; "design" isn't offered or counted.
    expect(rows.hidden).toBe(2);
    expect(
      ids(fieldRows(fields, ticket, { rail: true, all: true }).shown),
    ).toEqual(["filled", "card", "bug", "plain", "old", "agent"]);
    expect(
      ids(
        fieldRows(fields, ticket, { rail: true, all: false, picking: true })
          .shown,
      ),
    ).toContain("agent");
  });

  test("the strip shows filled fields that are on cards", () => {
    const rows = fieldRows(
      fields,
      { ...ticket, fields: [...ticket.fields, value("card", "b")] },
      { rail: false, all: false },
    );
    expect(ids(rows.shown)).toEqual(["card"]);
    expect(rows.hidden).toBe(2);
  });
});

test("values without a field here are kept from the Project that has them", () => {
  const projects = [
    { id: "mori", name: "Mori" },
    { id: "marketing", name: "Marketing", fields: [field("a"), field("b")] },
  ];
  const ticket = {
    project_id: "mori",
    fields: [value("a", "1"), value("b", "2")],
  };
  expect(keptFields(projects, ticket)).toEqual({
    from: "Marketing",
    values: ticket.fields,
  });
  expect(keptFields(projects, { ...ticket, project_id: "marketing" })).toEqual({
    from: null,
    values: [],
  });
});

test("a card takes the values of the fields on cards, never the Agent", () => {
  const fields = [
    field("a", { on_cards: true }),
    field("agent", { type: "agent", on_cards: true }),
    field("b", { on_cards: true }),
    field("off"),
  ];
  expect(
    ids(
      cardFields(fields, {
        fields: [value("b", "2"), value("off", "3"), value("a", "1")],
      }),
    ),
  ).toEqual(["a", "b"]);
});
