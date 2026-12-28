// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import type { ProjectField } from "@/lib/api/client";
import { FieldFilterSub } from "./FieldFilterSub";

window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};
afterEach(cleanup);

async function ask(type: ProjectField["type"], item: string) {
  const changed = vi.fn();
  render(
    <DropdownMenu open>
      <DropdownMenuTrigger>Filters</DropdownMenuTrigger>
      <DropdownMenuContent>
        <FieldFilterSub
          field={{
            id: "f",
            name: "Asked",
            type,
            on_cards: false,
            types: [],
            options: [],
          }}
          conditions={[]}
          onChange={changed}
          agents={[]}
          sub={{ open: true }}
          onFocusOutside={() => {}}
        />
      </DropdownMenuContent>
    </DropdownMenu>,
  );
  await act(async () => {
    fireEvent.click(screen.getByRole("menuitem", { name: item }));
  });
  return changed;
}

const enter = (box: HTMLElement, typed: string, isComposing = false) => {
  fireEvent.change(box, { target: { value: typed } });
  fireEvent.keyDown(box, { key: "Enter", isComposing });
};

test.each([
  ["date" as const, "Before…", "Date", "soon", "2026-12-31", "before"],
  ["date" as const, "After…", "Date", "2026-02-30", "2026-12-31", "after"],
  [
    "number" as const,
    "At least…",
    "Asked: At least",
    "many",
    "-2.5",
    "at_least",
  ],
])(
  "a %s filter (%s) takes only what it can read",
  async (type, item, name, bad, good, is) => {
    const changed = await ask(type, item);
    const box = screen.getByRole("textbox", { name });
    enter(box, bad);
    expect(changed).not.toHaveBeenCalled();
    expect(box.getAttribute("aria-invalid")).toBe("true");
    expect(screen.getByRole("alert").textContent).toBe(
      type === "date" ? "Not a day" : "Not a number",
    );
    // Under the box: below a month it would be out of sight.
    const follows = Node.DOCUMENT_POSITION_FOLLOWING;
    const alert = screen.getByRole("alert");
    expect(box.compareDocumentPosition(alert) & follows).toBeTruthy();
    const days = screen.queryByRole("group", { name: "Days" });
    if (days)
      expect(alert.compareDocumentPosition(days) & follows).toBeTruthy();
    enter(box, good);
    expect(changed).toHaveBeenLastCalledWith([{ is, value: good }]);
  },
);

test("Enter that ends a composed word adds no filter", async () => {
  const changed = await ask("text", "Contains…");
  enter(screen.getByRole("textbox"), "ニュース", true);
  expect(changed).not.toHaveBeenCalled();
});
