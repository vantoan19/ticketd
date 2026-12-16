import { composeStories } from "@storybook/react-vite";
import {
  cleanup,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { userEvent } from "storybook/test";
import { afterEach, expect, it } from "vitest";
import * as records from "@/features/tickets/RecordPicker.stories";
import * as tickets from "@/features/tickets/TicketPicker.stories";
import * as tags from "@/components/ui/tag-picker.stories";
import * as projects from "@/features/tickets/DraftPropertyPicker.stories";
import { TooltipProvider } from "@/components/ui/tooltip";
import * as rows from "@/features/tickets/TicketList.stories";
import * as links from "@/components/ui/record-link.stories";
import * as references from "@/features/tickets/ReferenceRow.stories";

afterEach(cleanup);

it(
  "filters recent records and excludes each keyboard selection",
  { timeout: 30000 },
  async () => {
    const { Recent } = composeStories(records);
    render(<Recent />);
    const trigger = screen.getByRole("button", { name: "Link a record" });
    await userEvent.click(trigger);
    const search = screen.getByLabelText(
      "Search records by title or reference",
    );
    await userEvent.type(search, "release");
    expect(await screen.findAllByRole("option")).toHaveLength(2);
    await userEvent.keyboard("{ArrowDown}{Enter}");
    await waitFor(() => expect(document.activeElement).toBe(trigger));
    expect(screen.getByText("Release notes")).toBeTruthy();
    expect(screen.getByRole("status").textContent).toBe("Linked records (1)");
    await userEvent.click(trigger);
    const reopened = screen.getByLabelText(
      "Search records by title or reference",
    );
    await userEvent.type(reopened, "release");
    expect(await screen.findAllByRole("option")).toHaveLength(1);
    await userEvent.type(reopened, "z");
    expect(await screen.findByText(/No records match/)).toBeTruthy();
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(document.activeElement).toBe(trigger));
    expect(screen.getByText("Release notes")).toBeTruthy();
    await userEvent.click(trigger);
    await userEvent.click(
      await screen.findByRole("option", { name: /Mobile/ }),
    );
    await waitFor(() => expect(document.activeElement).toBe(trigger));
    expect(screen.getByRole("status").textContent).toBe("Linked records (2)");
  },
);

it(
  "ranks the exact Ticket first, toggles it and clears unmatched results",
  { timeout: 30000 },
  async () => {
    const { Search } = composeStories(tickets);
    render(
      <TooltipProvider>
        <Search />
      </TooltipProvider>,
    );
    const trigger = screen.getByRole("button", { name: "Add tickets" });
    await userEvent.click(trigger);
    const search = screen.getByLabelText(
      "Search tickets by title or reference",
    );
    const hint = screen.getByRole("option", { name: /Type part of a title/ });
    expect(hint.getAttribute("aria-disabled")).toBe("true");
    await userEvent.type(search, "t-ds12");
    await screen.findByRole("option", { name: /Review release checklist/ });
    const rows = screen.getAllByRole("option");
    expect(rows).toHaveLength(2);
    expect(rows[0]?.textContent).toContain("Review release checklist");
    await userEvent.keyboard("{Enter}");
    expect(screen.getByText("1 selected")).toBeTruthy();
    await userEvent.keyboard("{Enter}");
    expect(screen.queryByText("1 selected")).toBeNull();
    await userEvent.type(search, "z");
    expect(await screen.findByText(/No tickets match/)).toBeTruthy();
    await userEvent.keyboard("{Backspace}");
    await screen.findByRole("option", { name: /Review release checklist/ });
    await userEvent.keyboard("{Enter}");
    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(document.activeElement).toBe(trigger));
    expect(screen.queryByText(/T-DS12/)).toBeNull();
    await userEvent.click(trigger);
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).queryByText("1 selected")).toBeNull();
    await userEvent.type(within(dialog).getByRole("combobox"), "t-ds12");
    await screen.findByRole("option", { name: /Review release checklist/ });
    await userEvent.keyboard("{Enter}");
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Add tickets" }),
    );
    await waitFor(() => expect(document.activeElement).toBe(trigger));
    expect(screen.getByText(/T-DS12/)).toBeTruthy();
  },
);

it(
  "reflects one draft Project selection in the trigger",
  { timeout: 30000 },
  async () => {
    const { Project } = composeStories(projects);
    render(
      <TooltipProvider>
        <Project />
      </TooltipProvider>,
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Project: none" }),
    );
    await userEvent.type(screen.getByLabelText("Search project…"), "mob");
    await userEvent.keyboard("{Enter}");
    expect(
      await screen.findByRole("button", { name: "Project: Mobile" }),
    ).toBeTruthy();
  },
);

it(
  "reuses an existing tag when case differs and allows a second tag",
  { timeout: 30000 },
  async () => {
    const { Tags } = composeStories(tags);
    render(<Tags />);
    await userEvent.click(
      screen.getByRole("button", { name: "Tags: Add tags" }),
    );
    const search = screen.getByLabelText("Search tags");
    await userEvent.type(search, "DOCS");
    expect(screen.getAllByRole("option")).toHaveLength(1);
    await userEvent.keyboard("{Enter}");
    await userEvent.clear(search);
    await userEvent.type(search, "launch");
    await userEvent.keyboard("{Enter}{Escape}");
    expect(
      await screen.findByRole("button", { name: "Tags: docs, launch" }),
    ).toBeTruthy();
  },
);

it(
  "opens a Ticket row independently of the bulk selection",
  { timeout: 30000 },
  async () => {
    const { List } = composeStories(rows);
    render(
      <TooltipProvider>
        <List />
      </TooltipProvider>,
    );
    await userEvent.click(
      screen.getByRole("checkbox", { name: "Select T-DS12" }),
    );
    const row = screen.getByRole("button", { name: /Publish release notes/ });
    await userEvent.click(row);
    expect(row.getAttribute("aria-pressed")).toBe("true");
    expect(
      (
        screen.getByRole("checkbox", {
          name: "Select T-DS12",
        }) as HTMLInputElement
      ).checked,
    ).toBe(true);
  },
);

it(
  "keeps a missing record readable and out of the tab order",
  { timeout: 30000 },
  async () => {
    const { Inline, Missing } = composeStories(links);
    const { unmount } = render(<Inline />);
    await userEvent.tab();
    await userEvent.keyboard("{Enter}");
    expect(screen.getByText("Opened T-DS12")).toBeTruthy();
    unmount();
    render(<Missing />);
    expect(screen.getByText("T-DS12")).toBeTruthy();
    expect(screen.queryByRole("button")).toBeNull();
  },
);

it(
  "opens a linked Ticket from the compact rail",
  { timeout: 30000 },
  async () => {
    const { Rail } = composeStories(references);
    render(
      <TooltipProvider>
        <Rail />
      </TooltipProvider>,
    );
    await userEvent.click(
      screen.getByRole("button", { name: /Review release checklist/ }),
    );
    expect(screen.getByText("Opened T-DS12")).toBeTruthy();
  },
);
