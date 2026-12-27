import { composeStories } from "@storybook/react-vite";
import {
  cleanup,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { userEvent } from "storybook/test";
import { afterEach, expect, it, vi } from "vitest";
import * as records from "./Records.stories";
import * as settings from "./RecordSettings.stories";

const { Create, Edit, Delete } = composeStories(records);
const { Inline, Conflict } = composeStories(settings);
afterEach(cleanup);

it(
  "blocks duplicate titles, creates a unique report and returns to its opener",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    render(<Create />);
    const opener = screen.getByRole("button", { name: "New report" });
    await user.click(opener);
    const field = screen.getByRole("textbox", { name: "Report title" });
    expect(document.activeElement).toBe(field);
    await user.type(field, "Weekly review");
    expect(field.getAttribute("aria-invalid")).toBe("true");
    const error = screen.getByRole("alert");
    expect(error.textContent).toBe("Choose a different title.");
    expect(field.getAttribute("aria-describedby")).toBe(error.id);
    await user.keyboard("{Enter}");
    expect(screen.getByRole("dialog")).toBeDefined();
    await user.clear(field);
    await user.keyboard("Release notes{Enter}");
    await waitFor(() => expect(document.activeElement).toBe(opener));
    expect(
      screen.getByRole("button", { name: "Edit Release notes" }),
    ).toBeDefined();
  },
);

it(
  "Escape keeps independent create and edit drafts until Cancel or successful save",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    render(<Edit />);
    const button = screen.getByRole("button", { name: "Edit Weekly review" });
    await user.click(button);
    const titleField = () =>
      screen.getByRole("textbox", { name: "Report title" });
    await user.clear(titleField());
    await user.keyboard("Review draft{Escape}");
    await waitFor(() => expect(document.activeElement).toBe(button));
    const create = screen.getByRole("button", { name: "New report" });
    await user.click(create);
    await user.keyboard("New draft{Escape}");
    await waitFor(() => expect(document.activeElement).toBe(create));
    const other = screen.getByRole("button", {
      name: "Edit Release checklist",
    });
    await user.click(other);
    expect(screen.getByDisplayValue("Release checklist")).toBe(titleField());
    await user.keyboard("{Escape}");
    await waitFor(() => expect(document.activeElement).toBe(other));
    await user.click(button);
    expect(screen.getByDisplayValue("Review draft")).toBe(titleField());
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(document.activeElement).toBe(button));
    await user.click(create);
    expect(screen.getByDisplayValue("New draft")).toBe(titleField());
    await user.keyboard("{Enter}");
    await waitFor(() => expect(document.activeElement).toBe(create));
    await user.click(create);
    expect(screen.getByDisplayValue("")).toBe(titleField());
    await user.keyboard("{Escape}");
    await waitFor(() => expect(document.activeElement).toBe(create));
    await user.click(button);
    const title = screen.getByRole("textbox", { name: "Report title" });
    expect(screen.getByDisplayValue("Weekly review")).toBe(title);
    await user.clear(title);
    await user.keyboard("May report{Enter}");
    await waitFor(() => expect(document.activeElement).toBe(button));
    expect(screen.getByRole("button", { name: "Edit May report" })).toBe(
      button,
    );
  },
);

it(
  "starts destructive confirmation on Cancel and recovers a failed delete",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    render(<Delete />);
    const opener = screen.getByRole("button", { name: "Delete Weekly review" });
    await user.click(opener);
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Cancel" }),
    );
    await user.keyboard("{Escape}");
    await waitFor(() => expect(document.activeElement).toBe(opener));
    await user.click(opener);
    const dialog = within(screen.getByRole("dialog"));
    await user.click(dialog.getByRole("button", { name: "Delete report" }));
    expect(dialog.getByRole("alert").textContent).toContain("Couldn't delete");
    expect(opener.isConnected).toBe(true);
    await user.click(dialog.getByRole("button", { name: "Retry" }));
    await waitFor(() =>
      expect(document.activeElement).toBe(
        screen.getByRole("button", { name: "New report" }),
      ),
    );
    expect(opener.isConnected).toBe(false);
  },
);

it(
  "retains an inline draft on invalid submission and cancels with Escape",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    render(<Inline />);
    await user.click(screen.getByRole("button", { name: "Edit author" }));
    const field = screen.getByRole("textbox", { name: "Author" });
    await user.clear(field);
    await user.keyboard("{Enter}");
    expect(field.getAttribute("aria-invalid")).toBe("true");
    await user.keyboard("Kim{Escape}");
    await waitFor(() =>
      expect(document.activeElement).toBe(
        screen.getByRole("button", { name: "Edit author" }),
      ),
    );
    expect(screen.getByText("Sam Lee")).toBeDefined();
  },
);

it(
  "requires an explicit choice when an author changed elsewhere",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    render(<Conflict />);
    await user.click(screen.getByRole("button", { name: "Edit author" }));
    const field = screen.getByRole("textbox", { name: "Author" });
    await user.clear(field);
    await user.keyboard("Kim{Enter}");
    const warning = await screen.findByRole("alert");
    expect(warning.textContent).toContain("Alex Chen");
    expect(screen.getByDisplayValue("Kim")).toBe(field);
    await user.keyboard("{Enter}");
    expect(screen.getByRole("alert")).toBe(warning);
    await user.click(screen.getByRole("button", { name: "Save my version" }));
    expect(await screen.findByText("Kim")).toBeDefined();
  },
);

it(
  "preserves a draft when the narrow section sheet jumps to Content",
  { timeout: 30000 },
  async () => {
    const matchMedia = window.matchMedia;
    const media = vi
      .spyOn(window, "matchMedia")
      .mockImplementation((query) => ({
        ...matchMedia(query),
        matches: query === "(max-width: 767px)",
      }));
    try {
      const user = userEvent.setup();
      render(<Inline />);
      await user.click(screen.getByRole("button", { name: "Edit author" }));
      const field = screen.getByRole("textbox", { name: "Author" });
      await user.clear(field);
      await user.keyboard("Kim");
      await user.click(
        screen.getByRole("button", { name: /Settings sections/ }),
      );
      const sheet = within(screen.getByRole("dialog"));
      await user.click(sheet.getByRole("button", { name: "Content" }));
      await waitFor(() =>
        expect(document.activeElement).toBe(
          screen.getByRole("heading", { name: "Content" }),
        ),
      );
      expect(screen.getByDisplayValue("Kim")).toBe(field);
    } finally {
      media.mockRestore();
    }
  },
);
