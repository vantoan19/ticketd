import { composeStories } from "@storybook/react-vite";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { userEvent } from "storybook/test";
import { afterEach, expect, it } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import * as navigation from "./Navigation.stories";

import * as layouts from "./NavigationLayouts.stories";

afterEach(cleanup);
const { Browse } = composeStories(navigation);

it(
  "returns to the same ticket, scroll position and narrowed results after Back",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    render(
      <TooltipProvider>
        <Browse stacked />
      </TooltipProvider>,
    );
    await user.type(screen.getByLabelText("Search tickets"), "release");
    screen.getByRole("combobox", { name: "Status: All" }).focus();
    await user.keyboard("{Enter}");
    await user.click(await screen.findByRole("option", { name: "Todo" }));
    screen.getByRole("combobox", { name: "Sort: Recent" }).focus();
    await user.keyboard("{Enter}");
    await user.click(await screen.findByRole("option", { name: "Title" }));
    const results = screen.getByRole("region", { name: "Matching tickets" });
    const first = screen.getByRole("button", {
      name: /Prepare release checklist/,
    });
    const next = screen.getByRole("button", { name: /Publish release notes/ });
    expect(
      first.compareDocumentPosition(next) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    results.scrollTop = 42;
    first.focus();
    await user.keyboard("{ArrowDown}{Enter}");
    const back = screen.getByRole("button", { name: "Back to All tickets" });
    expect(document.activeElement).toBe(back);
    await user.keyboard("{Enter}");
    const row = await screen.findByRole("button", {
      name: /Publish release notes/,
    });
    await waitFor(() => expect(document.activeElement).toBe(row));
    expect(screen.getByDisplayValue("release")).toBeTruthy();
    expect(screen.getByRole("combobox", { name: "Sort: Title" })).toBeTruthy();
    expect(screen.getByRole("combobox", { name: "Status: Todo" })).toBeTruthy();
    expect(
      screen.getByRole("region", { name: "Matching tickets" }).scrollTop,
    ).toBe(42);
  },
);

it(
  "toggles bulk rows with Space, extends a range and changes only those tickets",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    render(
      <TooltipProvider>
        <Browse />
      </TooltipProvider>,
    );
    const row = screen.getByRole("button", { name: /Publish release notes/ });
    row.focus();
    await user.keyboard(" {Shift>}{ArrowDown}{/Shift}");
    expect(screen.getByText("2 selected")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Mark done" }));
    expect(screen.queryByText("2 selected")).toBeNull();
    expect(screen.getByText("Marked 2 tickets done")).toBeTruthy();

    screen.getByRole("combobox", { name: "Status: All" }).focus();
    await user.keyboard("{Enter}");
    await user.click(await screen.findByRole("option", { name: "Done" }));
    expect(
      screen.getByRole("button", { name: /Publish release notes/ }),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", { name: /Review release date/ }),
    ).toBeTruthy();
    await waitFor(() =>
      expect(
        screen.queryByRole("button", { name: /Prepare release checklist/ }),
      ).toBeNull(),
    );
  },
);

it(
  "remembers each destination independently and resets an active destination",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    const { ApplicationShell } = composeStories(layouts);
    render(
      <TooltipProvider>
        <ApplicationShell />
      </TooltipProvider>,
    );
    await user.type(screen.getByRole("searchbox"), "Publish");
    await user.click(screen.getByRole("button", { name: "In progress" }));
    expect((screen.getByRole("searchbox") as HTMLInputElement).value).toBe("");
    await user.click(screen.getByRole("button", { name: "All tickets" }));
    expect((screen.getByRole("searchbox") as HTMLInputElement).value).toBe(
      "Publish",
    );
    await user.click(screen.getByRole("button", { name: "All tickets" }));
    expect((screen.getByRole("searchbox") as HTMLInputElement).value).toBe("");
  },
);

it(
  "gives the supporting pane its own heading and a path back to the list",
  { timeout: 30000 },
  async () => {
    const { SupportingPane } = composeStories(layouts);
    render(
      <TooltipProvider>
        <SupportingPane />
      </TooltipProvider>,
    );
    expect(
      screen.getByRole("complementary", { name: "Ticket context" }),
    ).toBeTruthy();
    await userEvent.click(
      screen.getByRole("button", { name: "Back to All tickets" }),
    );
    expect(screen.queryByRole("complementary")).toBeNull();
    expect(
      screen.getByRole("region", { name: "Matching tickets" }),
    ).toBeTruthy();
  },
);
