// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuShortcut,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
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

test("a compact action menu can opt into segment corners", async () => {
  render(
    <DropdownMenu open modal={false}>
      <DropdownMenuTrigger>Add</DropdownMenuTrigger>
      <DropdownMenuContent rowRadius="segment">
        <DropdownMenuItem>New Design</DropdownMenuItem>
        <DropdownMenuItem>Add files</DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>,
  );
  const menu = await screen.findByRole("menu");
  expect(menu.getAttribute("data-row-radius")).toBe("segment");
  expect(within(menu).getAllByRole("menuitem")).toHaveLength(2);
});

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

test("Escape closes only the active submenu and returns focus to its trigger", async () => {
  const user = userEvent.setup();
  render(
    <DropdownMenu modal={false}>
      <DropdownMenuTrigger>Report actions</DropdownMenuTrigger>
      <DropdownMenuContent>
        <DropdownMenuSub>
          <DropdownMenuSubTrigger>Sort rows</DropdownMenuSubTrigger>
          <DropdownMenuSubContent>
            <DropdownMenuItem>By title</DropdownMenuItem>
          </DropdownMenuSubContent>
        </DropdownMenuSub>
      </DropdownMenuContent>
    </DropdownMenu>,
  );

  const trigger = screen.getByRole("button", { name: "Report actions" });
  trigger.focus();
  await user.keyboard("{Enter}");
  const submenuTrigger = await screen.findByRole("menuitem", {
    name: "Sort rows",
  });
  submenuTrigger.focus();
  await user.keyboard("{ArrowRight}");
  expect(
    await screen.findByRole("menuitem", { name: "By title" }),
  ).toBeTruthy();

  await user.keyboard("{Escape}");
  expect(screen.queryByRole("menuitem", { name: "By title" })).toBeNull();
  expect(
    await screen.findByRole("menu", { name: "Report actions" }),
  ).toBeTruthy();
  expect(document.activeElement).toBe(submenuTrigger);

  await user.keyboard("{Escape}");
  expect(screen.queryByRole("menu", { name: "Report actions" })).toBeNull();
  expect(document.activeElement).toBe(trigger);
});

test.each([
  ["ltr", "ArrowLeft", "ArrowRight"],
  ["rtl", "ArrowRight", "ArrowLeft"],
] as const)(
  "Escape and the closing arrow keep a clicked %s submenu closed when its earlier hover timer runs",
  async (direction, closingArrow, openingArrow) => {
    vi.useFakeTimers();
    try {
      render(
        <DropdownMenu dir={direction} modal={false}>
          <DropdownMenuTrigger>Report actions</DropdownMenuTrigger>
          <DropdownMenuContent>
            <DropdownMenuSub>
              <DropdownMenuSubTrigger>Sort rows</DropdownMenuSubTrigger>
              <DropdownMenuSubContent>
                <DropdownMenuItem>By title</DropdownMenuItem>
              </DropdownMenuSubContent>
            </DropdownMenuSub>
          </DropdownMenuContent>
        </DropdownMenu>,
      );
      fireEvent.pointerDown(
        screen.getByRole("button", { name: "Report actions" }),
        { button: 0 },
      );
      const trigger = screen.getByRole("menuitem", { name: "Sort rows" });
      fireEvent.pointerMove(trigger, { pointerType: "mouse" });
      fireEvent.click(trigger);
      expect(screen.getByRole("menuitem", { name: "By title" })).toBeTruthy();
      fireEvent.keyDown(trigger, { key: "Escape" });
      expect(screen.queryByRole("menuitem", { name: "By title" })).toBeNull();
      expect(document.activeElement).toBe(trigger);
      fireEvent.keyDown(trigger, { key: closingArrow });

      await act(() => vi.advanceTimersByTimeAsync(101));
      expect(screen.queryByRole("menuitem", { name: "By title" })).toBeNull();
      expect(document.activeElement).toBe(trigger);

      fireEvent.keyDown(trigger, { key: openingArrow });
      expect(document.activeElement).toBe(
        screen.getByRole("menuitem", { name: "By title" }),
      );
    } finally {
      vi.useRealTimers();
    }
  },
);
