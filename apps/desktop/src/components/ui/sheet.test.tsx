// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { Button } from "@/components/ui/button";
import {
  Sheet,
  SheetContent,
  SheetFooter,
  SheetTitle,
} from "@/components/ui/sheet";

afterEach(cleanup);

test("renders F2 leading and trailing slots on SheetFooter", () => {
  render(
    <Sheet open>
      <SheetContent showCloseButton={false} aria-describedby={undefined}>
        <SheetTitle>Edit agent</SheetTitle>
        <SheetFooter
          leading={
            <Button variant="ghost-destructive" size="sm">
              Delete
            </Button>
          }
          trailing={
            <>
              <Button variant="ghost" size="sm">
                Cancel
              </Button>
              <Button size="sm">Save</Button>
            </>
          }
        />
      </SheetContent>
    </Sheet>,
  );

  const footer = document.querySelector('[data-slot="sheet-footer"]');
  const leading = footer?.querySelector('[data-slot="sheet-footer-leading"]');
  const trailing = footer?.querySelector('[data-slot="sheet-footer-trailing"]');

  expect(
    leading?.contains(screen.getByRole("button", { name: "Delete" })),
  ).toBe(true);
  expect(
    trailing?.contains(screen.getByRole("button", { name: "Cancel" })),
  ).toBe(true);
  expect(trailing?.contains(screen.getByRole("button", { name: "Save" }))).toBe(
    true,
  );
});

test("omits empty leading wrapper when leading is falsy while keeping trailing anchored", () => {
  render(
    <Sheet open>
      <SheetContent showCloseButton={false} aria-describedby={undefined}>
        <SheetTitle>New agent</SheetTitle>
        <SheetFooter
          leading={false}
          trailing={
            <>
              <Button variant="ghost" size="sm">
                Cancel
              </Button>
              <Button size="sm">Save</Button>
            </>
          }
        />
      </SheetContent>
    </Sheet>,
  );

  const footer = document.querySelector('[data-slot="sheet-footer"]');
  expect(
    footer?.querySelector('[data-slot="sheet-footer-leading"]'),
  ).toBeNull();
  expect(
    footer
      ?.querySelector('[data-slot="sheet-footer-trailing"]')
      ?.contains(screen.getByRole("button", { name: "Save" })),
  ).toBe(true);
});

test("preserves left-edge nav sheet geometry attributes", () => {
  render(
    <Sheet open>
      <SheetContent
        side="left"
        size="nav"
        showCloseButton={false}
        aria-describedby={undefined}
      >
        <SheetTitle>Navigation</SheetTitle>
      </SheetContent>
    </Sheet>,
  );

  const dialog = screen.getByRole("dialog", { name: "Navigation" });
  expect(dialog.getAttribute("data-side")).toBe("left");
  expect(dialog.getAttribute("data-size")).toBe("nav");
});
