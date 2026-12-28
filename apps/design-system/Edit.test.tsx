import { composeStories } from "@storybook/react-vite";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { userEvent } from "storybook/test";
import { afterEach, expect, it } from "vitest";
import * as stories from "./Edit.stories";

afterEach(cleanup);
const { Recover } = composeStories(stories);

it(
  "retains the edited report through a failed retry and returns focus after saving",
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
    const details = screen.getByRole("button", { name: "Details" });
    const diagnostic = "Synthetic report store timed out";
    expect(screen.queryByText(diagnostic)).toBeNull();
    await user.tab({ shift: true });
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Cancel" }),
    );
    await user.tab({ shift: true });
    expect(document.activeElement).toBe(details);
    await user.keyboard("{Enter}");
    expect(details.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByText(diagnostic)).toBeTruthy();
    await user.tab();
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Copy details" }),
    );
    await user.tab({ shift: true });
    await user.keyboard("{Enter}");
    expect(screen.queryByText(diagnostic)).toBeNull();
    await user.tab({ shift: true });
    expect(document.activeElement).toBe(retry);
    await user.keyboard("{Enter}");
    expect(screen.getAllByRole("alert")).toHaveLength(1);
    expect(screen.getByDisplayValue("Release notes")).toBe(title);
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

it(
  "Escape keeps a failed edit and Cancel explicitly discards it",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    render(<Recover />);
    const opener = screen.getByRole("button", { name: "Edit report" });
    await user.click(opener);
    await user.clear(screen.getByRole("textbox", { name: "Report title" }));
    await user.keyboard("Draft title{Enter}");
    expect(screen.getByRole("alert").textContent).toContain("Couldn't save");
    await user.keyboard("{Escape}");
    await waitFor(() => expect(document.activeElement).toBe(opener));
    await user.click(opener);
    expect(screen.getByDisplayValue("Draft title")).toBeDefined();
    expect(screen.getByRole("button", { name: "Retry" })).toBeDefined();
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(document.activeElement).toBe(opener));
    await user.click(opener);
    expect(screen.getByDisplayValue("Weekly review")).toBeDefined();
    expect(screen.queryByRole("alert")).toBeNull();
  },
);
