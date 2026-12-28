// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { useState } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { Folder, Layers } from "lucide-react";
import { ChoiceList } from "@/components/ui/choice-list";
import { Picker } from "@/components/ui/picker";
import { TagPicker } from "@/components/ui/tag-picker";

window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

afterEach(cleanup);

test("single-choice ChoiceList marks the current value, places clear last after a separator, and renders no footer buttons", () => {
  const onSelect = vi.fn();
  render(
    <ChoiceList
      label="Project choices"
      searchPlaceholder="Search projects"
      selected="p1"
      onSelect={onSelect}
      groups={[
        {
          value: "p1",
          label: "Core",
          icon: <Folder aria-hidden="true" />,
        },
        {
          value: "p2",
          label: "Desktop",
          icon: <Folder aria-hidden="true" />,
        },
      ]}
      clear={{ value: "", label: "No project" }}
    />,
  );

  expect(
    screen.getByRole("combobox", { name: "Project choices" }),
  ).toBeTruthy();
  expect(screen.getByPlaceholderText("Search projects")).toBeTruthy();
  expect(screen.queryAllByRole("button")).toHaveLength(0);

  const options = screen.getAllByRole("option");
  expect(options.map((option) => option.textContent)).toEqual([
    "Core",
    "Desktop",
    "No project",
  ]);
  expect(options[0]?.getAttribute("aria-checked")).toBe("true");
  expect(options[1]?.getAttribute("aria-checked")).toBe("false");
  expect(options[2]?.getAttribute("aria-checked")).toBe("false");

  const separators = screen.getAllByRole("separator");
  expect(separators).toHaveLength(1);
  expect(
    Boolean(
      options[1]!.compareDocumentPosition(separators[0]!) &
      Node.DOCUMENT_POSITION_FOLLOWING,
    ),
  ).toBe(true);
  expect(
    Boolean(
      separators[0]!.compareDocumentPosition(options[2]!) &
      Node.DOCUMENT_POSITION_FOLLOWING,
    ),
  ).toBe(true);

  fireEvent.click(options[1]!);
  expect(onSelect).toHaveBeenCalledWith("p2");
});

test("ChoiceList keeps hairlines between visible groups while filtering", () => {
  const { rerender } = render(
    <ChoiceList
      label="Project choices"
      selected=""
      onSelect={vi.fn()}
      groups={[]}
      clear={{ value: "", label: "No project" }}
    />,
  );
  expect(screen.queryAllByRole("separator")).toHaveLength(0);

  rerender(
    <ChoiceList
      label="Records"
      onSelect={vi.fn()}
      groups={[
        { heading: "Linked to this ticket", choices: [] },
        {
          heading: "Recent",
          choices: [{ value: "t1", reference: "T-AB1", label: "Fix bug" }],
        },
      ]}
    />,
  );
  expect(screen.queryAllByRole("separator")).toHaveLength(0);

  rerender(
    <ChoiceList
      label="Records"
      searchPlaceholder="Search records"
      onSelect={vi.fn()}
      groups={[
        {
          heading: "Linked to this ticket",
          choices: [{ value: "t1", reference: "T-AB1", label: "Review bug" }],
        },
        {
          heading: "Recent",
          choices: [{ value: "d1", label: "Architecture review" }],
        },
      ]}
    />,
  );
  expect(screen.getAllByRole("separator")).toHaveLength(1);
  const search = screen.getByRole("combobox", { name: "Records" });
  fireEvent.change(search, { target: { value: "review" } });
  expect(screen.getAllByRole("option")).toHaveLength(2);
  expect(screen.getAllByRole("separator")).toHaveLength(1);

  fireEvent.change(search, { target: { value: "t-ab1" } });
  expect(screen.getByRole("option", { name: /Review bug/ })).toBeTruthy();
  expect(screen.queryByText("Recent")).toBeNull();
  expect(screen.queryAllByRole("separator")).toHaveLength(0);
});

test("TagPicker stays open while toggling checks, offers Create for unmatched queries, and clears the search after creating", () => {
  function Harness() {
    const [values, setValues] = useState<string[]>(["ui"]);
    return (
      <TagPicker
        label="Tags"
        values={values}
        onChange={setValues}
        suggestions={["UI", "ui", "backend", "BACKEND", "backend"]}
      />
    );
  }
  render(<Harness />);

  fireEvent.click(screen.getByRole("button", { name: "Tags: ui" }));
  const dialog = screen.getByRole("dialog", { name: "Tags choices" });
  expect(within(dialog).queryAllByRole("button")).toHaveLength(0);
  expect(
    within(dialog).getByRole("listbox").getAttribute("aria-multiselectable"),
  ).toBe("true");

  const uiOption = within(dialog).getByRole("option", { name: "ui" });
  const backendOption = within(dialog).getByRole("option", { name: "backend" });
  expect(uiOption.getAttribute("aria-checked")).toBe("true");
  expect(backendOption.getAttribute("aria-checked")).toBe("false");

  // Multi-choice toggling keeps the popover open.
  fireEvent.click(backendOption);
  expect(screen.getByRole("dialog", { name: "Tags choices" })).toBeTruthy();
  expect(
    within(dialog)
      .getByRole("option", { name: "backend" })
      .getAttribute("aria-checked"),
  ).toBe("true");

  // Selecting another tag keeps its position in the list for keyboard follow-up.
  fireEvent.click(uiOption);
  expect(
    within(dialog)
      .getAllByRole("option")
      .map((option) => option.textContent),
  ).toEqual(["ui", "backend"]);
  // Unmatched query filters existing choices, offers Create "…" at the bottom, and clears query on create.
  const search = within(dialog).getByRole("combobox", {
    name: "Tags choices",
  });
  expect(within(dialog).getByPlaceholderText("Search tags")).toBeTruthy();
  fireEvent.change(search, { target: { value: "urgent" } });
  expect(within(dialog).queryByRole("option", { name: "ui" })).toBeNull();
  expect(within(dialog).queryByRole("option", { name: "backend" })).toBeNull();
  const createRow = within(dialog).getByRole("option", {
    name: "Create “urgent”",
  });
  fireEvent.click(createRow);

  expect(screen.getByRole("dialog", { name: "Tags choices" })).toBeTruthy();
  expect((search as HTMLInputElement).value).toBe("");
  expect(
    within(dialog)
      .getByRole("option", { name: "urgent" })
      .getAttribute("aria-checked"),
  ).toBe("true");

  // Exact case-insensitive match never offers a duplicate Create row.
  fireEvent.change(search, { target: { value: "URGENT" } });
  expect(within(dialog).queryByRole("option", { name: /^Create/ })).toBeNull();
});

test("Picker separates groups and clearing options cleanly without an orphan top separator", () => {
  const onValueChange = vi.fn();
  render(
    <Picker
      label="Plan"
      value="p1"
      onValueChange={onValueChange}
      options={[
        { value: "p1", label: "Q3", icon: <Layers aria-hidden="true" /> },
        {
          value: "p2",
          label: "Q2",
          group: "Archived",
          icon: <Layers aria-hidden="true" />,
        },
        { value: "", label: "No Plan", clear: true },
      ]}
    />,
  );

  const trigger = screen.getByRole("combobox", { name: "Plan: Q3" });
  fireEvent.keyDown(trigger, { key: "Enter" });
  const listbox = screen.getByRole("listbox");
  const options = within(listbox).getAllByRole("option");
  expect(options.map((option) => option.textContent)).toEqual([
    "Q3",
    "Q2",
    "No Plan",
  ]);
  expect(within(listbox).getByText("Archived")).toBeTruthy();
  expect(
    listbox.querySelectorAll('[data-slot="select-separator"]'),
  ).toHaveLength(2);
  cleanup();

  render(
    <Picker
      label="Plan"
      value=""
      onValueChange={onValueChange}
      options={[{ value: "", label: "No Plan", clear: true }]}
    />,
  );
  fireEvent.keyDown(screen.getByRole("combobox", { name: "Plan: No Plan" }), {
    key: "Enter",
  });
  expect(
    screen
      .getByRole("listbox")
      .querySelectorAll('[data-slot="select-separator"]'),
  ).toHaveLength(0);
});
