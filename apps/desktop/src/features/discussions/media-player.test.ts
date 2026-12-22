// @vitest-environment jsdom
import { describe, expect, test, vi } from "vitest";
import { currentMs, seekTo } from "./media-player";

function media(duration: number, readyState = 1) {
  const element = document.createElement("audio");
  Object.defineProperty(element, "duration", { value: duration });
  Object.defineProperty(element, "readyState", { value: readyState });
  element.pause = vi.fn();
  return element;
}

describe("seekTo", () => {
  test("stops the player at the start of the moment or range", async () => {
    const element = media(120);
    expect(await seekTo(element, { start_ms: 83_500, end_ms: 95_000 })).toBe(
      true,
    );
    expect(element.currentTime).toBe(83.5);
    expect(element.pause).toHaveBeenCalled();
    expect(currentMs(element)).toBe(83_500);
  });

  test("a time past the end leaves the player where it was", async () => {
    const element = media(60);
    element.currentTime = 12;
    expect(await seekTo(element, { start_ms: 83_000, end_ms: null })).toBe(
      false,
    );
    expect(element.currentTime).toBe(12);
  });

  test("waits for the length of a player that is still loading", async () => {
    const element = media(120, 0);
    const seeking = seekTo(element, { start_ms: 30_000, end_ms: null });
    expect(element.currentTime).toBe(0);
    element.dispatchEvent(new Event("loadedmetadata"));
    expect(await seeking).toBe(true);
    expect(element.currentTime).toBe(30);
  });
});
