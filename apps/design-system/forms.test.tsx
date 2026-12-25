import { composeStories } from "@storybook/react-vite";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { userEvent } from "storybook/test";
import { afterEach, expect, it } from "vitest";
import * as lists from "@/components/ui/choice-list.stories";
import * as actions from "@/components/ui/icon-button.stories";
import * as fields from "@/components/ui/field.stories";
import * as choices from "@/components/ui/picker.stories";
import * as search from "@/components/ui/search-input.stories";

afterEach(cleanup);

it(
  "links a required field to its error and allows keyboard correction",
  { timeout: 30000 },
  async () => {
    const { Validation } = composeStories(fields);
    render(<Validation />);
    const user = userEvent.setup();
    const title = screen.getByRole("textbox", { name: "Report title" });
    const hint = screen.getByText("Use a short name for the report.");
    await user.tab();
    expect(document.activeElement).toBe(title);
    expect(title.getAttribute("aria-describedby")).toBe(hint.id);
    await user.keyboard("{Enter}");
    const error = screen.getByRole("alert");
    expect(error.textContent).toBe(
      "Enter a report title so readers can distinguish it from other reports about the same work.",
    );
    expect(title.getAttribute("aria-describedby")).toBe(
      `${error.id} ${hint.id}`,
    );
    expect(document.activeElement).toBe(title);
    await user.tab();
    expect(document.activeElement).toBe(
      screen.getByRole("textbox", { name: "Notes (optional)" }),
    );
    await user.tab({ shift: true });
    expect(document.activeElement).toBe(title);
    await user.keyboard("Monthly review");
    expect(screen.queryByRole("alert")).toBeNull();
    expect(title.getAttribute("aria-describedby")).toBe(hint.id);
    await user.keyboard("{Enter}");
    expect(screen.getByRole("status").textContent).toBe("Saved Monthly review");
  },
);

it(
  "restores all results on Escape without moving focus",
  { timeout: 30000 },
  async () => {
    const { Filter } = composeStories(search);
    render(<Filter />);
    const input = screen.getByRole("searchbox", { name: "Search reports" });
    const user = userEvent.setup();
    await user.click(input);
    await user.keyboard("unknown");
    expect(screen.getByText("No matches")).toBeDefined();
    await user.keyboard("{Escape}");
    expect(screen.getByText("Weekly review")).toBeDefined();
    expect(document.activeElement).toBe(input);
  },
);

it.each([
  { tiles: "rows", arrow: "ArrowDown" },
  { tiles: "default", arrow: "ArrowRight" },
] as const)(
  "keeps the report layout and independent settings separate ($tiles)",
  { timeout: 30000 },
  async ({ tiles, arrow }) => {
    const { Preferences } = composeStories(choices);
    render(<Preferences tiles={tiles} />);
    expect(screen.getAllByText("Group by")).toHaveLength(1);
    expect(
      screen.getByRole("combobox", { name: "Group by: Status" }).textContent,
    ).toBe("Status");
    const user = userEvent.setup();
    await user.click(screen.getByRole("radio", { name: "List" }));
    await user.keyboard(`{${arrow}>}`);
    const board = screen.getByRole("radio", { name: "Board" });
    await waitFor(() =>
      expect(board.getAttribute("aria-checked")).toBe("true"),
    );
    await user.keyboard(`{/${arrow}}`);
    await user.tab();
    const dates = screen.getByRole("switch", { name: "Include dates" });
    expect(document.activeElement).toBe(dates);
    await user.keyboard(" ");
    expect(dates.getAttribute("aria-checked")).toBe("true");
    expect(board.getAttribute("aria-checked")).toBe("true");
  },
);

it(
  "adds a second choice by keyboard without losing the first",
  { timeout: 30000 },
  async () => {
    const { Multiple } = composeStories(lists);
    render(<Multiple />);
    const user = userEvent.setup();
    const trigger = screen.getByRole("button", { name: /Report sections/ });
    trigger.focus();
    await user.keyboard("{Enter}");
    expect(
      await screen.findByRole("combobox", { name: "Report sections" }),
    ).toBe(document.activeElement);
    await user.keyboard("notes");
    await waitFor(() =>
      expect(
        screen
          .getByRole("option", { name: "Notes" })
          .getAttribute("aria-selected"),
      ).toBe("true"),
    );
    await user.keyboard("{Enter}");
    expect(trigger.textContent).toContain("2 selected");
    expect(screen.getByRole("combobox")).toBe(document.activeElement);
    await user.keyboard("{Escape}");
    await waitFor(() => expect(document.activeElement).toBe(trigger));
  },
);

it(
  "exposes disabled utilities and a named keyboard action",
  { timeout: 30000 },
  async () => {
    const { FileActions } = composeStories(actions);
    render(<FileActions />);
    const user = userEvent.setup();
    await user.tab();
    const pin = screen.getByRole("button", { name: "Pin report" });
    expect(document.activeElement).toBe(pin);
    await user.keyboard(" ");
    expect(pin.getAttribute("aria-pressed")).toBe("true");
    expect(
      screen.getByRole("button", { name: /Show in/ }).hasAttribute("disabled"),
    ).toBe(true);
  },
);
