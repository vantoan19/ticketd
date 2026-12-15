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
    const title = screen.getByRole("textbox", { name: "Report title" });
    await userEvent.click(title);
    await userEvent.keyboard("{Enter}");
    const error = screen.getByRole("alert");
    expect(error.textContent).toBe("Enter a report title.");
    expect(title.getAttribute("aria-describedby")).toBe(error.id);
    expect(document.activeElement).toBe(title);
    await userEvent.keyboard("Monthly review{Enter}");
    expect(screen.queryByRole("alert")).toBeNull();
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

// Radix measures form controls and scrolls options in a real viewport.
window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

it(
  "keeps the report layout and independent settings separate",
  { timeout: 30000 },
  async () => {
    const { Preferences } = composeStories(choices);
    render(<Preferences />);
    const user = userEvent.setup();
    await user.click(screen.getByRole("radio", { name: "List" }));
    await user.keyboard("{ArrowRight>}");
    const board = screen.getByRole("radio", { name: "Board" });
    await waitFor(() =>
      expect(board.getAttribute("aria-checked")).toBe("true"),
    );
    await user.keyboard("{/ArrowRight}");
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
    await user.click(screen.getByRole("combobox", { name: "Report sections" }));
    await user.keyboard("notes");
    await waitFor(() =>
      expect(
        screen
          .getByRole("option", { name: "Notes" })
          .getAttribute("aria-selected"),
      ).toBe("true"),
    );
    await user.keyboard("{Enter}");
    expect(screen.getByRole("status").textContent).toBe("2 selected");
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
