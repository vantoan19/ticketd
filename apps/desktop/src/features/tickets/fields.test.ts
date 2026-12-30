import { afterEach, describe, expect, test, vi } from "vitest";
import type { ProjectField } from "@/lib/api/client";
import {
  cardFields,
  fieldRows,
  formatDay,
  formatNumber,
  keptFields,
  localToday,
  weekStart,
} from "./fields";
import {
  monthDays,
  parseDay,
  parseNumber,
  weekdayHeads,
} from "./fields-editor";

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
    if (zone === undefined) delete process.env.TZ;
    else process.env.TZ = zone;
    vi.useRealTimers();
  });

  // West and east of UTC, on the last day of a month.
  test.each([
    ["Pacific/Pago_Pago", 660],
    ["Pacific/Kiritimati", -840],
  ])("a day is the same day in %s", (timeZone, offset) => {
    process.env.TZ = timeZone;
    expect(new Date(2026, 10, 30).getTimezoneOffset()).toBe(offset);
    vi.useFakeTimers({ now: new Date(2026, 10, 30, 23, 59) });
    expect(localToday()).toBe("2026-11-30");
    expect(formatDay("2026-11-30", { locale: "en-US" })).toBe("Nov 30");
    const month = monthDays("2026-11", 0);
    expect(month[0]).toBe("2026-11-01");
    expect(month).toContain("2026-11-30");
    expect(month).toHaveLength(35);
    expect(parseDay("Nov 30", "en-US")).toBe("2026-11-30");
  });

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
    ["2026/12/4", "en-US", "2026-12-04"],
    ["12/4/27", "en-US", "2027-12-04"],
    // Never half a date: what isn't understood goes on as typed.
    ["Dec 4 or 5", "en-US", "Dec 4 or 5"],
    ["13/45", "en-US", "13/45"],
    ["4/12/202", "de-DE", "4/12/202"],
    // "mar" is Tuesday as well as March.
    ["3 mar", "es-ES", "2026-03-03"],
    // Albanian "sht" is Saturday and September: the weekday that comes first is cut first.
    ["mar, 1 sht", "sq", "2026-09-01"],
    // What names the month counts, whatever weekday is written with it.
    ["12月5日周五", "zh-CN", "2026-12-05"],
  ])("reads %j in %s", (text, locale, day) => {
    vi.useFakeTimers({ now: new Date(2026, 11, 2) });
    expect(parseDay(text, locale)).toBe(day);
  });

  test.each([
    ...["en-US", "en-GB", "de-DE", "fr-FR", "vi", "ja", "pt-BR"],
    // Languages whose own calendar or digits are not the ones a day is stored in.
    ...["th-TH", "fa-IR", "ar-EG"],
    // Weekdays inside other words or against the day, and months like weekdays.
    ...["es-ES", "it-IT", "hu-HU", "he-IL", "ca-ES", "et-EE"],
    ...["zh-CN", "zh-TW", "zh-HK"],
    "sq",
  ])("the box's own text is read back in %s", (locale) => {
    vi.useFakeTimers({ now: new Date(2026, 11, 2) });
    for (const year of [2026, 2027])
      for (let month = 1; month <= 12; month++)
        for (const date of [1, 4, 12, 28]) {
          const day = `${year}-${String(month).padStart(2, "0")}-${String(date).padStart(2, "0")}`;
          for (const weekday of [true, false]) {
            const text = formatDay(day, { locale, weekday });
            expect([text, parseDay(text, locale)]).toEqual([text, day]);
          }
        }
  });

  test.each(["en-US", "de-DE", "vi", "pt-BR", "ja"])(
    "the weekday heads of %s tell the days apart",
    (locale) => {
      const heads = weekdayHeads(monthDays("2026-12", 0), locale);
      // Portuguese has no narrow names that differ; the short ones are as usual.
      if (locale !== "pt-BR") expect(new Set(heads).size).toBe(7);
      expect(heads).toHaveLength(7);
    },
  );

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

test.each(["sv-SE", "fa-IR", "ar-EG", "he-IL"])(
  "a negative number is read back in %s",
  (locale) => {
    const text = formatNumber(-1200.5, locale, { grouping: false });
    expect(parseNumber(text, locale)).toBe("-1200.5");
  },
);

test.each(["de-DE", "fa-IR", "ar-EG"])(
  "a number box's own text is read back in %s",
  (locale) => {
    const text = formatNumber(1200.5, locale, { grouping: false });
    expect(parseNumber(text, locale)).toBe("1200.5");
  },
);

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

test.each(["en-US", "en-IN", "de-DE", "fr-FR", "vi"])(
  "what the number box shows in %s is read back",
  (locale) => {
    for (const number of [0.5, 1234.5, 1234567.25, -1234.5]) {
      for (const grouping of [false, true]) {
        const shown = formatNumber(number, locale, { grouping });
        expect(Number(parseNumber(shown, locale))).toBe(number);
      }
    }
  },
);
