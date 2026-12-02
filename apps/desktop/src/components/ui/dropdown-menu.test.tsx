// @vitest-environment jsdom
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, beforeAll, expect, test } from "vitest";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "./dropdown-menu";

beforeAll(() => {
  window.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
  Element.prototype.scrollIntoView = () => {};
});
afterEach(cleanup);

test("a shortcut hint stays visible without changing the item's accessible name", async () => {
  render(
    <DropdownMenu open modal={false}>
      <DropdownMenuTrigger>Open</DropdownMenuTrigger>
      <DropdownMenuContent>
        <DropdownMenuItem aria-keyshortcuts="Meta+Shift+C">
          <svg aria-hidden="true" />
          Copy reference
          <DropdownMenuShortcut>⇧⌘C</DropdownMenuShortcut>
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>,
  );

  const item = await screen.findByRole("menuitem", { name: "Copy reference" });
  const shortcut = within(item).getByText("⇧⌘C");
  expect(shortcut.getAttribute("aria-hidden")).toBe("true");
  expect(item.getAttribute("aria-keyshortcuts")).toBe("Meta+Shift+C");
});

test("a disabled item with a reason describes itself and keeps its leading icon first", async () => {
  render(
    <DropdownMenu open modal={false}>
      <DropdownMenuTrigger>Open</DropdownMenuTrigger>
      <DropdownMenuContent>
        <DropdownMenuItem disabled reason="Already synced with GitHub.">
          <svg data-testid="publish-icon" aria-hidden="true" />
          Publish to GitHub…
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>,
  );

  const item = await screen.findByRole("menuitem", {
    name: "Publish to GitHub…",
    description: "Already synced with GitHub.",
  });
  expect(item.getAttribute("aria-disabled")).toBe("true");
  const describedBy = item.getAttribute("aria-describedby");
  expect(describedBy).toBeTruthy();
  const reason = document.getElementById(describedBy!);
  expect(reason?.textContent).toBe("Already synced with GitHub.");
  expect(item.firstElementChild).toBe(screen.getByTestId("publish-icon"));
});
