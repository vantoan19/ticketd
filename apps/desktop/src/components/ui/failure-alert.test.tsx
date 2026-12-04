// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { FailureDetails } from "./failure-alert";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

it("renders FailureDetails popover with diagnostics in PopoverBody and Copy details bottom-right in F2 PopoverFooter", async () => {
  const writeText = vi.fn().mockRejectedValueOnce(new Error("no clipboard"));
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText },
  });

  render(
    <FailureDetails
      variant="popover"
      details="sqlite busy: database is locked"
    />,
  );

  fireEvent.click(screen.getByRole("button", { name: "Details" }));
  const dialog = await screen.findByRole("dialog", { name: "Failure details" });
  const body = dialog.querySelector('[data-slot="popover-body"]');
  const footer = dialog.querySelector('[data-slot="popover-footer"]');

  expect(body?.textContent).toContain("sqlite busy: database is locked");
  expect(footer?.getAttribute("data-variant")).toBe("actions");

  const copyButton = within(dialog).getByRole("button", {
    name: "Copy details",
  });
  expect(
    footer
      ?.querySelector('[data-slot="popover-footer-trailing"]')
      ?.contains(copyButton),
  ).toBe(true);

  fireEvent.click(copyButton);
  const note = await waitFor(() => within(dialog).getByRole("status"));
  expect(note.textContent).toContain("Copy unavailable. Select the text.");
  expect(
    footer
      ?.querySelector('[data-slot="popover-footer-leading"]')
      ?.contains(note),
  ).toBe(true);
});

it("keeps inline FailureDetails without a PopoverFooter", () => {
  render(<FailureDetails details="raw error" />);
  fireEvent.click(screen.getByRole("button", { name: "Details" }));
  expect(screen.getByText("raw error")).toBeTruthy();
  expect(document.querySelector('[data-slot="popover-footer"]')).toBeNull();
});
