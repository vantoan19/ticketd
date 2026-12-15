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

test("T-UB727: active={false} hides the bar and feedback, and active={true} restores it", () => {
  const { rerender } = render(
    <div className="ticket-detail">
      <FloatingEditBar
        active={false}
        status={<span role="status">Saved</span>}
        controlsRef={() => {}}
        feedback={<div role="alert">Save failed</div>}
        onDone={vi.fn()}
      />
    </div>,
  );

  expect(screen.queryByRole("group", { name: "Edit controls" })).toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();

  rerender(
    <div className="ticket-detail">
      <FloatingEditBar
        active
        status={<span role="status">Saved</span>}
        controlsRef={() => {}}
        feedback={<div role="alert">Save failed</div>}
        onDone={vi.fn()}
      />
    </div>,
  );

  expect(screen.getByRole("group", { name: "Edit controls" })).toBeTruthy();
  expect(screen.getByRole("alert").textContent).toBe("Save failed");
});

test("T-UB727: hides automatically when an ancestor inside .ticket-detail becomes hidden and restores when shown", async () => {
  const { container } = render(
    <div className="ticket-detail">
      <div className="detail-content" hidden>
        <FloatingEditBar
          status={<span role="status">Saved</span>}
          controlsRef={() => {}}
          feedback={<div role="alert">Save failed</div>}
          onDone={vi.fn()}
        />
      </div>
    </div>,
  );

  expect(screen.queryByRole("group", { name: "Edit controls" })).toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();

  const page = container.querySelector(".detail-content") as HTMLElement;
  page.hidden = false;
  await vi.waitFor(() =>
    expect(screen.getByRole("group", { name: "Edit controls" })).toBeTruthy(),
  );

  page.hidden = true;
  await vi.waitFor(() =>
    expect(screen.queryByRole("group", { name: "Edit controls" })).toBeNull(),
  );
});
