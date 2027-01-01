// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { preloadAllLazyViews } from "@/app/lazy-view";
import { useState, type ComponentProps } from "react";
import { TicketFilters } from "./TicketFilters";

vi.mock("@/lib/api/client", () => ({
  client: { searchTags: vi.fn(async () => ["bug", "ui"]) },
}));

beforeAll(async () => {
  await preloadAllLazyViews();
});

afterEach(cleanup);

function props(
  overrides: Partial<ComponentProps<typeof TicketFilters>> = {},
): ComponentProps<typeof TicketFilters> {
  return {
    query: "",
    setQuery: vi.fn(),
    plan: "",
    setPlan: vi.fn(),
    status: "",
    setStatus: vi.fn(),
    tags: "",
    setTags: vi.fn(),
    tagGroups: [],
    setTagGroups: vi.fn(),
    tagVocabulary: undefined,
    availability: "",
    setAvailability: vi.fn(),
    family: "",
    setFamily: vi.fn(),
    plans: [],
    resetPaging: vi.fn(),
    navigation: { kind: "all", project: "all", plan: "" },
    clearFilters: vi.fn(),
    scopeName: "All tickets",
    total: 7,
    scopeTotal: null,
    ...overrides,
  };
}

test("ticket controls expose Filters and leave search to the palette", () => {
  render(<TicketFilters part="controls" {...props()} />);
  expect(screen.getByRole("button", { name: "Filters" }).textContent).toBe(
    "Filters",
  );
  expect(screen.queryByRole("button", { name: "Search tickets" })).toBeNull();
});

test("Filters opens as a menu with focus on its first dimension, never on a clear action (list F-02)", async () => {
  const p = props();
  render(<TicketFilters part="controls" {...p} />);
  fireEvent.keyDown(screen.getByRole("button", { name: "Filters" }), {
    key: "Enter",
  });
  await act(async () => {});
  const menu = screen.getByRole("menu", { name: /^Filters/ });
  expect(menu).toBeTruthy();
  expect(document.activeElement?.textContent).toContain("Status");
  // Enter on the focused row opens its submenu; nothing is cleared.
  fireEvent.keyDown(document.activeElement!, { key: "Enter" });
  await act(async () => {});
  expect(p.clearFilters).not.toHaveBeenCalled();
  expect(p.setQuery).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("menuitemradio", { name: /In review/ }));
  expect(p.setStatus).toHaveBeenCalledWith("In review");
});

test("tags check in their submenu and stay one chip for the dimension", async () => {
  const setTags = vi.fn();
  render(<TicketFilters part="controls" {...props({ setTags })} />);
  fireEvent.keyDown(screen.getByRole("button", { name: "Filters" }), {
    key: "Enter",
  });
  await act(async () => {});
  fireEvent.keyDown(screen.getByRole("menuitem", { name: /Tags/ }), {
    key: "ArrowRight",
  });
  await act(async () => {});
  fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "ui" }));
  expect(setTags).not.toHaveBeenCalled();
  for (
    let tries = 0;
    tries < 3 && screen.queryAllByRole("menu").length;
    tries++
  ) {
    fireEvent.keyDown(document.activeElement ?? document.body, {
      key: "Escape",
    });
    await act(async () => {});
  }
  expect(setTags).toHaveBeenCalledWith("ui");
  cleanup();

  render(<TicketFilters part="chips" {...props({ tags: "ui, bug" })} />);
  const chips = screen.getByLabelText("Active filters");
  expect(chips.textContent).toContain("Tagsui and bug");
  expect(
    screen.getAllByRole("button", { name: /^Remove Tags filter$/ }),
  ).toHaveLength(1);
});

test("Clear filters clears the filters only; the search keeps its own chip (list F-09)", () => {
  const p = props({ query: "capture", status: "Todo" });
  render(<TicketFilters part="chips" {...p} />);
  fireEvent.click(screen.getByRole("button", { name: "Clear filters" }));
  expect(p.clearFilters).toHaveBeenCalled();
  expect(p.setQuery).not.toHaveBeenCalled();
  fireEvent.click(
    screen.getByRole("button", { name: "Remove Search: capture" }),
  );
  expect(p.setQuery).toHaveBeenCalledWith("");
});

test("a search alone offers no Clear filters", () => {
  render(<TicketFilters part="chips" {...props({ query: "capture" })} />);
  expect(screen.getByLabelText("Active filters")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Clear filters" })).toBeNull();
});

test("a tag group applies its staged choices as one filter on dismissal", async () => {
  function Filters() {
    const [tagGroups, setTagGroups] = useState<
      { group_id: string; tag_ids: string[]; include_empty: boolean }[]
    >([]);
    return (
      <TicketFilters
        {...props()}
        tagGroups={tagGroups}
        setTagGroups={setTagGroups}
        tagVocabulary={{
          groups: [{ id: "type", name: "Type" }],
          tags: [
            { id: "bug-id", name: "bug", group_id: "type" },
            { id: "design-id", name: "design", group_id: "type" },
          ],
        }}
      />
    );
  }
  render(<Filters />);
  async function openType(label: string) {
    fireEvent.keyDown(screen.getByRole("button", { name: label }), {
      key: "Enter",
    });
    await act(async () => {});
    fireEvent.keyDown(screen.getByRole("menuitem", { name: /^Type/ }), {
      key: "ArrowRight",
    });
    await act(async () => {});
  }
  async function dismiss() {
    for (
      let tries = 0;
      tries < 3 && screen.queryAllByRole("menu").length;
      tries++
    ) {
      fireEvent.keyDown(document.activeElement ?? document.body, {
        key: "Escape",
      });
      await act(async () => {});
    }
  }
  await openType("Filters");
  fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "bug" }));
  fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "design" }));
  fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "No type" }));
  expect(screen.queryByLabelText("Active filters")).toBeNull();
  await dismiss();
  expect(
    screen.getByRole("button", { name: "Filters, 1 active" }),
  ).toBeTruthy();
  expect(screen.getByLabelText("Active filters").textContent).toContain(
    "Typebug, design or no type",
  );
  expect(
    screen.getAllByRole("button", { name: "Remove Type filter" }),
  ).toHaveLength(1);

  await openType("Filters, 1 active");
  for (const name of ["bug", "design", "No type"]) {
    const checkbox = screen.getByRole("menuitemcheckbox", { name });
    expect(checkbox.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(checkbox);
  }
  await dismiss();
  expect(screen.getByRole("button", { name: "Filters" })).toBeTruthy();
  expect(screen.queryByLabelText("Active filters")).toBeNull();
});

test("tag group submenu gives every option and clearing row a leading icon separated by a hairline", async () => {
  render(
    <TicketFilters
      part="controls"
      {...props()}
      tagVocabulary={{
        groups: [{ id: "priority", name: "Priority" }],
        tags: [
          { id: "p0", name: "urgent", group_id: "priority" },
          { id: "p1", name: "high", group_id: "priority" },
        ],
      }}
    />,
  );
  fireEvent.keyDown(screen.getByRole("button", { name: "Filters" }), {
    key: "Enter",
  });
  await act(async () => {});
  fireEvent.keyDown(screen.getByRole("menuitem", { name: /^Priority/ }), {
    key: "ArrowRight",
  });
  await act(async () => {});

  const sub = screen.getByRole("menu", { name: "Priority" });
  const items = within(sub).getAllByRole("menuitemcheckbox");
  expect(items.map((item) => item.textContent)).toEqual([
    "urgent",
    "high",
    "No priority",
  ]);
  for (const item of items) {
    expect(item.querySelector("svg[aria-hidden='true']")).not.toBeNull();
  }
  expect(within(sub).getAllByRole("separator")).toHaveLength(1);
});

test("the type filter keeps a deleted selection until removed and applies live types and No type together", async () => {
  const setTypeFilter = vi.fn();
  render(
    <TicketFilters
      {...props()}
      types={[{ id: "bug", name: "Bug", icon: "Bug", color: "red" }]}
      typeFilter={{ ids: ["missing"], include_empty: false }}
      setTypeFilter={setTypeFilter}
    />,
  );
  expect(screen.getByLabelText("Active filters").textContent).toContain(
    "Deleted",
  );
  fireEvent.keyDown(screen.getByRole("button", { name: "Filters, 1 active" }), {
    key: "Enter",
  });
  await act(async () => {});
  fireEvent.keyDown(screen.getByRole("menuitem", { name: /^Type/ }), {
    key: "ArrowRight",
  });
  await act(async () => {});

  const deleted = screen.getByRole("menuitemcheckbox", { name: "Deleted" });
  expect(deleted.getAttribute("aria-checked")).toBe("true");
  fireEvent.click(deleted);
  fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "Bug" }));
  fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "No type" }));

  expect(setTypeFilter).not.toHaveBeenCalled();
  for (
    let tries = 0;
    tries < 3 && screen.queryAllByRole("menu").length;
    tries++
  ) {
    fireEvent.keyDown(document.activeElement ?? document.body, {
      key: "Escape",
    });
    await act(async () => {});
  }
  expect(setTypeFilter).toHaveBeenCalledWith({
    ids: ["bug"],
    include_empty: true,
  });
});
