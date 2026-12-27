// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test } from "vitest";
import { forgetKept, useKept } from "./kept";

function Words({ place }: { place: string }) {
  const [words, setWords] = useKept("artifact:a1", "");
  return (
    <input
      aria-label={place}
      value={words}
      onChange={(event) => setWords(event.target.value)}
    />
  );
}

afterEach(() => {
  cleanup();
  forgetKept();
});

test("words typed in one place show in another that is open on the same thing", async () => {
  render(
    <>
      <Words place="Page" />
      <Words place="Tab" />
    </>,
  );
  await userEvent.type(screen.getByLabelText("Tab"), "Too dark");
  expect(screen.getByLabelText<HTMLInputElement>("Page").value).toBe(
    "Too dark",
  );
});
