import * as cards from "@/components/ui/card.stories";
import * as sidebar from "@/components/ui/sidebar.stories";
import { composeStories } from "@storybook/react-vite";
import { cleanup, render, screen } from "@testing-library/react";
import { userEvent } from "storybook/test";
import { afterEach, expect, it } from "vitest";
import * as panes from "@/components/ui/resizable.stories";
import * as lists from "@/components/ui/grouped-list.stories";

afterEach(cleanup);

const { Browse } = composeStories(lists);

it(
  "moves from a group heading to a row, then focuses the first newly loaded row",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    render(<Browse />);
    const group = screen.getByRole("button", { name: /Current work/ });
    group.focus();
    await user.keyboard("{ArrowDown}");
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Release notes" }),
    );
    await user.tab();
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Show 2 more documents" }),
    );
    await user.keyboard("{Enter}");
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Review checklist" }),
    );
    expect(screen.queryByRole("button", { name: /Show/ })).toBeNull();
    await user.keyboard("{Home}{Enter}");
    expect(group.getAttribute("aria-expanded")).toBe("false");
  },
);

it(
  "filters the navigator without changing the open document and restores focus on Escape",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    const { SearchDocuments } = composeStories(panes);
    render(<SearchDocuments />);
    const search = screen.getByRole("button", { name: "Search documents" });
    await user.click(search);
    const field = screen.getByRole("searchbox");
    expect(document.activeElement).toBe(field);
    await user.keyboard("checklist");
    expect(screen.queryByRole("button", { name: "Release notes" })).toBeNull();
    expect(
      screen.getByRole("heading", { name: "Release notes" }),
    ).toBeDefined();
    await user.keyboard("{Escape}");
    expect(screen.getByRole("button", { name: "Release notes" })).toBeDefined();
    await user.keyboard("{Escape}");
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Search documents" }),
    );
  },
);
it("announces only the current sidebar page", { timeout: 30000 }, async () => {
  const user = userEvent.setup();
  const { Destinations } = composeStories(sidebar);
  render(<Destinations />);
  const button = screen.getByRole("button", { name: "Documents" });
  button.focus();
  await user.keyboard("{Enter}");
  expect(button.getAttribute("aria-current")).toBe("page");
  expect(
    screen
      .getByRole("button", { name: "Tickets" })
      .hasAttribute("aria-current"),
  ).toBe(false);
});
it(
  "returns to the disclosure when prerequisites close",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    const { Setup } = composeStories(cards);
    render(<Setup />);
    const trigger = screen.getByRole("button", { name: "Access requirements" });
    trigger.focus();
    await user.keyboard("{Enter}");
    expect(trigger.getAttribute("aria-expanded")).toBe("true");
    await user.keyboard("{Escape}");
    expect(trigger.getAttribute("aria-expanded")).toBe("false");
    expect(document.activeElement).toBe(trigger);
  },
);
