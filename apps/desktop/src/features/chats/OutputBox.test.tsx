// @vitest-environment jsdom

import { fireEvent, render, screen } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import { OutputBox } from "./OutputBox";

test("long command output can wrap inline and open the same retained output in a file tab", () => {
  const output = Array.from({ length: 20 }, (_, line) => `line ${line}`).join(
    "\n",
  );
  const open = vi.fn();
  render(
    <OutputBox
      id="build"
      command="npm run build"
      output={output}
      onOpen={open}
    />,
  );
  const wrap = screen.getByRole("button", { name: "Wrap" });
  expect(wrap.getAttribute("aria-pressed")).toBe("false");
  fireEvent.click(wrap);
  expect(wrap.getAttribute("aria-pressed")).toBe("true");
  fireEvent.click(screen.getByRole("button", { name: "Open in tab" }));
  expect(open).toHaveBeenCalledWith(
    { command: "npm run build", text: output, wrap: true },
    expect.any(HTMLElement),
  );
  expect(document.querySelector(".chat-output")).not.toBeNull();
});
