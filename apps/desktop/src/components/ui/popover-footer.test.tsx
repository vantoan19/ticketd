// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Button } from "@/components/ui/button";
import {
  PopoverFooter as PopoverFooterFromPopover,
  PopoverFooterRow as PopoverFooterRowFromPopover,
} from "@/components/ui/popover";
import {
  PopoverFooter,
  PopoverFooterRow,
} from "@/components/ui/popover-footer";

afterEach(cleanup);

it("exports PopoverFooter and PopoverFooterRow from popover.tsx as well", () => {
  expect(PopoverFooterFromPopover).toBe(PopoverFooter);
  expect(PopoverFooterRowFromPopover).toBe(PopoverFooterRow);
});

it("renders F2 horizontal leading and trailing action slots when leading or trailing is provided", () => {
  const onClear = vi.fn();
  const onApply = vi.fn();
  render(
    <PopoverFooter
      leading={
        <Button variant="ghost" size="compact" onClick={onClear}>
          Clear
        </Button>
      }
      trailing={
        <Button size="compact" onClick={onApply}>
          Set reminder
        </Button>
      }
    />,
  );

  const footer = document.querySelector('[data-slot="popover-footer"]');
  expect(footer?.getAttribute("data-variant")).toBe("actions");

  const leading = footer?.querySelector('[data-slot="popover-footer-leading"]');
  const trailing = footer?.querySelector(
    '[data-slot="popover-footer-trailing"]',
  );
  const clear = screen.getByRole("button", { name: "Clear" });
  const apply = screen.getByRole("button", { name: "Set reminder" });

  expect(leading?.contains(clear)).toBe(true);
  expect(trailing?.contains(apply)).toBe(true);

  fireEvent.click(clear);
  fireEvent.click(apply);
  expect(onClear).toHaveBeenCalledTimes(1);
  expect(onApply).toHaveBeenCalledTimes(1);
});

it("omits an empty leading wrapper when leading is falsy and keeps trailing right-anchored", () => {
  render(
    <PopoverFooter
      leading={false}
      trailing={
        <>
          <Button variant="ghost" size="compact">
            Cancel
          </Button>
          <Button variant="destructive" size="compact">
            Delete
          </Button>
        </>
      }
    />,
  );

  const footer = document.querySelector('[data-slot="popover-footer"]');
  expect(footer?.getAttribute("data-variant")).toBe("actions");
  expect(
    footer?.querySelector('[data-slot="popover-footer-leading"]'),
  ).toBeNull();
  const trailing = footer?.querySelector(
    '[data-slot="popover-footer-trailing"]',
  );
  expect(
    trailing?.contains(screen.getByRole("button", { name: "Cancel" })),
  ).toBe(true);
  expect(
    trailing?.contains(screen.getByRole("button", { name: "Delete" })),
  ).toBe(true);
});

it("places children in the trailing slot when variant is actions", () => {
  render(
    <PopoverFooter variant="actions">
      <Button size="compact">Apply</Button>
    </PopoverFooter>,
  );

  const footer = document.querySelector('[data-slot="popover-footer"]');
  expect(footer?.getAttribute("data-variant")).toBe("actions");
  expect(
    footer
      ?.querySelector('[data-slot="popover-footer-trailing"]')
      ?.contains(screen.getByRole("button", { name: "Apply" })),
  ).toBe(true);
});

it("preserves stacked PopoverFooterRow destination links for default and card variants", () => {
  const onRefresh = vi.fn();
  const { rerender } = render(
    <PopoverFooter>
      <PopoverFooterRow action onClick={onRefresh}>
        Refresh
      </PopoverFooterRow>
      <PopoverFooterRow external>Open on GitHub</PopoverFooterRow>
    </PopoverFooter>,
  );

  const footer = document.querySelector('[data-slot="popover-footer"]');
  expect(footer?.getAttribute("data-variant")).toBe("default");
  expect(
    footer?.querySelector('[data-slot="popover-footer-leading"]'),
  ).toBeNull();
  expect(
    footer?.querySelector('[data-slot="popover-footer-trailing"]'),
  ).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "Refresh" }));
  expect(onRefresh).toHaveBeenCalledTimes(1);
  expect(screen.getByRole("button", { name: "Open on GitHub" })).toBeTruthy();

  rerender(
    <PopoverFooter variant="card">
      <PopoverFooterRow>Discovery settings</PopoverFooterRow>
    </PopoverFooter>,
  );
  expect(footer?.getAttribute("data-variant")).toBe("card");
  expect(
    screen.getByRole("button", { name: "Discovery settings" }),
  ).toBeTruthy();
});
