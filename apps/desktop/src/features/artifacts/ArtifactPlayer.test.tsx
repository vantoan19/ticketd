// @vitest-environment jsdom
import { act, cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { ArtifactPlayer } from "./ArtifactPlayer";

afterEach(cleanup);

function player(at: number, duration: number) {
  const media = document.createElement("audio");
  Object.defineProperty(media, "duration", { value: duration });
  media.pause = () => {};
  Object.defineProperty(media, "currentTime", {
    value: at,
    writable: true,
    configurable: true,
  });
  return media;
}

test.each([
  ["three seconds from here", 4, 14, true, 4000, 7000],
  ["the last three seconds near the end", 13, 14, true, 11000, 14000],
  ["all of a short sound", 1, 2, true, 0, 2000],
  ["one moment of a film", 8, 14, false, 8000, null],
])("marks %s", async (_name, at, duration, audio, start_ms, end_ms) => {
  const user = userEvent.setup();
  const onMark = vi.fn();
  render(
    <ArtifactPlayer media={player(at, duration)} audio={audio} onMark={onMark}>
      <span />
    </ArtifactPlayer>,
  );

  await user.click(
    screen.getByRole("button", {
      name: audio ? "Mark 3 seconds" : "Comment here",
    }),
  );

  expect(onMark).toHaveBeenCalledWith({ start_ms, end_ms });
});

test("stays on screen while the clock runs between two looks", () => {
  const media = player(0, 14);
  let clock = 0;
  Object.defineProperty(media, "currentTime", { get: () => (clock += 0.5) });
  render(
    <ArtifactPlayer media={media} audio onMark={vi.fn()}>
      <span />
    </ArtifactPlayer>,
  );
  const line = screen.getByRole<HTMLInputElement>("slider", { name: "Seek" });
  const before = Number(line.value);

  act(() => void media.dispatchEvent(new Event("timeupdate")));

  expect(Number(line.value)).toBeGreaterThan(before);
});
