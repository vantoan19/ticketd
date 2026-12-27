import { describe, expect, test } from "vitest";
import { formatTime } from "./media-time";

describe("formatTime", () => {
  test("a moment reads as the player shows it", () => {
    expect(formatTime({ start_ms: 83_900, end_ms: null })).toBe("1:23");
    expect(formatTime({ start_ms: 3_723_000, end_ms: null })).toBe("1:02:03");
  });
  test("a range names both ends", () => {
    expect(formatTime({ start_ms: 5_000, end_ms: 95_500 })).toBe("0:05–1:35");
  });
});
