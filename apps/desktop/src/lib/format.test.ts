import { describe, expect, it } from "vitest";
import {
  agoInWords,
  agoSentence,
  compactAgo,
  formatCount,
  formatDay,
  listTime,
  ofTotal,
  plural,
} from "./format";

describe("compactAgo", () => {
  const now = Date.parse("2026-01-15T12:00:00Z");
  const at = (ms: number) => new Date(now - ms).toISOString();
  it("reads the shortest age, then a short date after a week", () => {
    expect(compactAgo(at(10_000), now)).toBe("now");
    expect(compactAgo(at(2 * 60_000), now)).toBe("2m");
    expect(compactAgo(at(6 * 60_000), now)).toBe("6m");
    expect(compactAgo(at(3_600_000), now)).toBe("1h");
    expect(compactAgo(at(2 * 3_600_000), now)).toBe("2h");
    expect(compactAgo(at(86_400_000), now)).toBe("1d");
    expect(compactAgo(at(14 * 86_400_000), now)).toMatch(/Jan|1/);
    expect(compactAgo(at(14 * 86_400_000), now)).not.toMatch(/w$/);
    expect(compactAgo("nope", now)).toBeNull();
  });
});

describe("counts", () => {
  it("writes one plural and one filtered-of-total form", () => {
    expect(plural(1, "comment")).toBe("1 comment");
    expect(plural(3, "comment")).toBe("3 comments");
    expect(plural(1284, "ticket")).toBe("1,284 tickets");
    expect(plural(2, "match", "matches")).toBe("2 matches");
    expect(ofTotal(3, 12)).toBe("3 of 12");
    expect([0, 1318, 9999, 10_612, 12_480].map(formatCount)).toEqual([
      "0",
      "1,318",
      "9,999",
      "11k",
      "12k",
    ]);
    expect(ofTotal(3, 12_480)).toBe("3 of 12k");
  });
});

describe("listTime", () => {
  // Wednesday 25 Nov 2026, 23:50 local time.
  const now = new Date(2026, 10, 25, 23, 50).getTime();
  const at = (...parts: [number, number, number, number?, number?]) =>
    new Date(...parts).toISOString();
  const read = (timestamp: string) => listTime(timestamp, now, "en-GB");
  it("tells a time of day today, a weekday this week, a date this year, then the full date", () => {
    expect(read(at(2026, 10, 25, 23, 43))).toBe("23:43");
    expect(read(at(2026, 10, 25, 14, 5))).toBe("14:05");
    expect(read(at(2026, 10, 24, 23, 59))).toBe("Tue");
    expect(read(at(2026, 10, 19, 0, 0))).toBe("Thu");
    expect(read(at(2026, 10, 18, 12, 0))).toBe("18 Nov");
    expect(read(at(2026, 0, 3, 9, 0))).toBe("3 Jan");
    expect(read(at(2025, 10, 25, 9, 0))).toBe("25 Nov 2025");
  });
  it("returns null for a value that is not a date", () => {
    expect(read("nope")).toBeNull();
  });
});

describe("agoSentence", () => {
  it("says Yesterday only for the previous calendar day", () => {
    const early = new Date(2026, 11, 10, 1, 0).getTime();
    expect(agoSentence(new Date(2026, 11, 9, 0, 30).toISOString(), early)).toBe(
      "Yesterday",
    );
    // Over 24 hours ago, but two calendar days back.
    const morning = new Date(2026, 11, 10, 9, 0).getTime();
    expect(
      agoSentence(new Date(2026, 11, 8, 20, 0).toISOString(), morning),
    ).toBe("1d ago");
  });
});

describe("agoInWords", () => {
  const now = new Date(2026, 11, 31, 11, 0).getTime();
  const ago = (...parts: [number, number, number, number, number]) =>
    agoInWords(new Date(...parts).toISOString(), now);
  it("counts minutes and hours, then names the day", () => {
    expect(ago(2026, 11, 31, 10, 59)).toBe("1 min ago");
    expect(ago(2026, 11, 31, 10, 48)).toBe("12 min ago");
    expect(ago(2026, 11, 31, 8, 0)).toBe("3 hr ago");
    // Under 24 hours is still an age, even across midnight.
    expect(ago(2026, 11, 30, 12, 0)).toBe("23 hr ago");
    expect(ago(2026, 11, 30, 9, 0)).toBe("Yesterday");
    expect(ago(2026, 11, 22, 9, 0)).toMatch(/22/);
    expect(agoInWords(new Date(now + 5_000).toISOString(), now)).toBe(
      "just now",
    );
    expect(agoInWords("nope", now)).toBe("nope");
  });
});

describe("formatDay", () => {
  const now = new Date(2026, 11, 31, 11, 0).getTime();
  it("adds the year once it is another one", () => {
    expect(formatDay(new Date(2026, 11, 25, 12, 0).toISOString(), now)).toMatch(
      /25/,
    );
    expect(
      formatDay(new Date(2026, 11, 25, 12, 0).toISOString(), now),
    ).not.toMatch(/2026/);
    expect(formatDay(new Date(2025, 11, 25, 12, 0).toISOString(), now)).toMatch(
      /2025/,
    );
    expect(formatDay("nope", now)).toBe("nope");
  });
});
