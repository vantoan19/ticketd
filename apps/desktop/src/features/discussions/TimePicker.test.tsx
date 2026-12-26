// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, describe, expect, test } from "vitest";
import type { TimeSpan } from "./media-time";
import { TimePicker } from "./TimePicker";

let playing = 0;

function Harness() {
  const [value, setValue] = useState<TimeSpan | null>(null);
  return (
    <TimePicker value={value} onChange={setValue} currentMs={() => playing} />
  );
}

afterEach(cleanup);

describe("TimePicker", () => {
  test("picks a moment, then a range, by keyboard alone", async () => {
    const user = userEvent.setup();
    render(<Harness />);

    playing = 83_000;
    await user.tab();
    await user.keyboard("{Enter}");
    expect(screen.getByText("At 1:23")).toBeDefined();

    playing = 95_000;
    screen.getByRole("button", { name: "End range here" }).focus();
    await user.keyboard(" ");
    expect(screen.getByText("At 1:23–1:35")).toBeDefined();

    await user.click(
      screen.getByRole("button", { name: "Comment on the whole File instead" }),
    );
    expect(screen.queryByText(/^At /)).toBeNull();
  });

  test("a range cannot end before it starts", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    playing = 83_000;
    await user.click(screen.getByRole("button", { name: "Use current time" }));
    playing = 10_000;
    await user.click(screen.getByRole("button", { name: "End range here" }));

    expect(screen.getByText("At 1:23")).toBeDefined();
    expect(screen.getByRole("status").textContent).toBe(
      "Play past 1:23 to end a range there.",
    );
  });
});
