import { describe, expect, it } from "vitest";
import { terminalLineHeight } from "./terminal-theme";

describe("terminalLineHeight", () => {
  it("scales the measured cell height to the 22px design row", () => {
    expect(terminalLineHeight(17)).toBeCloseTo(22 / 17);
    expect(Math.ceil(17 * terminalLineHeight(17))).toBe(22);
  });

  it("never goes below 1, and ignores a failed measurement", () => {
    expect(terminalLineHeight(30)).toBe(1);
    expect(terminalLineHeight(0)).toBe(1);
    expect(terminalLineHeight(Number.NaN)).toBe(1);
  });
});
