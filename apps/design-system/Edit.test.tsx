import { composeStories } from "@storybook/react-vite";
import { render, screen, waitFor } from "@testing-library/react";
import { userEvent } from "storybook/test";
import { expect, it } from "vitest";
import * as stories from "./Edit.stories";

const { Recover } = composeStories(stories);

// Radix measures the switch and scrolls the active option in a real browser.
window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

it(
  "retains the edited report on failure and returns focus after a keyboard retry",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    render(<Recover />);
    const opener = screen.getByRole("button", { name: "Edit report" });
    await user.tab();
    expect(document.activeElement).toBe(opener);
    await user.keyboard("{Enter}");
    const title = screen.getByRole("textbox", { name: "Report title" });
    expect(document.activeElement).toBe(title);
    await user.clear(title);
    await user.keyboard("Release notes");
    await user.tab();
    await user.keyboard("{Enter}");
    const project = screen.getByRole("option", { name: "Project" });
    await user.keyboard("{ArrowDown}");
    await waitFor(() => expect(document.activeElement).toBe(project));
    await user.keyboard("{Enter}");
    const picker = screen.getByRole("combobox", { name: "Group by: Project" });
    // Radix can return focus to the containing dialog when the option
    // unmounts in jsdom. Continue by keyboard from either position.
    if (document.activeElement === screen.getByRole("dialog")) {
      await user.tab();
      await user.tab();
    }
    expect(document.activeElement).toBe(picker);
    await user.tab();
    await user.keyboard(" ");
    await user.tab();
    await user.keyboard(" ");
    await user.tab();
    await user.tab();
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Save changes" }),
    );
    await user.keyboard("{Enter}");
    expect(screen.getByRole("alert").textContent).toContain("Couldn't save");
    expect(screen.getByDisplayValue("Release notes")).toBe(title);
    expect(screen.getByRole("combobox", { name: "Group by: Project" })).toBe(
      picker,
    );
    expect(screen.getAllByRole("switch", { checked: true })).toHaveLength(2);
    const retry = screen.getByRole("button", { name: "Retry" });
    await user.tab({ shift: true });
    await user.tab({ shift: true });
    expect(document.activeElement).toBe(retry);
    await user.keyboard("{Enter}");
    await waitFor(() => expect(document.activeElement).toBe(opener));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByText("Release notes")).toBeTruthy();
    expect(screen.getByRole("status").textContent).toContain(
      "Grouped by project · Dates · Totals",
    );
  },
);
