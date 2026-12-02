// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { FloatingEditBar } from "@/features/markdown/FloatingEditBar";

afterEach(cleanup);

test("renders status, hosted controls, and a compact far-right Done editing button with subtle Esc key hint", () => {
  const onDone = vi.fn();
  render(
    <div className="ticket-detail">
      <FloatingEditBar
        status={<span role="status">Saved</span>}
        controlsRef={(element) => {
          if (element) element.textContent = "Formatting tools";
        }}
        onDone={onDone}
      />
    </div>,
  );

  const bar = screen.getByRole("group", { name: "Edit controls" });
  expect(within(bar).getByRole("status").textContent).toBe("Saved");
  expect(bar.textContent).toContain("Formatting tools");

  const done = within(bar).getByRole("button", { name: "Done editing" });
  expect(done.getAttribute("data-size")).toBe("compact");
  expect(done.getAttribute("aria-keyshortcuts")).toBe("Escape");

  const hint = done.querySelector('[data-slot="button-key-hint"]');
  expect(hint).not.toBeNull();
  expect(hint?.textContent).toBe("Esc");
  expect(hint?.getAttribute("aria-hidden")).toBe("true");
  expect(bar.lastElementChild).toBe(done);

  fireEvent.click(done);
  expect(onDone).toHaveBeenCalledTimes(1);
});

test("omits Done editing when onDone is absent and renders custom actions at the trailing edge", () => {
  render(
    <div className="ticket-detail">
      <FloatingEditBar
        status="Draft saved"
        controlsRef={() => {}}
        actions={<button type="button">Post</button>}
      />
    </div>,
  );

  const bar = screen.getByRole("group", { name: "Edit controls" });
  expect(
    within(bar).queryByRole("button", { name: "Done editing" }),
  ).toBeNull();
  expect(within(bar).getByRole("button", { name: "Post" })).toBeTruthy();
});
