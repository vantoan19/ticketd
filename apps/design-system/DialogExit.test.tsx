import { composeStories } from "@storybook/react-vite";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import * as records from "./Records.stories";
import * as editing from "./Edit.stories";
import * as popovers from "@/components/ui/popover.stories";
import * as dialogs from "@/components/ui/dialog-shell.stories";

const { Create } = composeStories(records);
const { Recover } = composeStories(editing);
const { Placement } = composeStories(popovers);
const { Review, Confirmation } = composeStories(dialogs);

beforeEach(() => {
  // Radix reads a live animation name. jsdom otherwise removes the dialog immediately.
  const read = window.getComputedStyle;
  vi.spyOn(window, "getComputedStyle").mockImplementation((element, pseudo) => {
    const style = read(element, pseudo);
    if (
      element.matches(
        '[data-slot="dialog-content"],[data-slot="popover-content"]',
      )
    ) {
      Object.defineProperty(style, "animationName", {
        configurable: true,
        get: () =>
          element.getAttribute("data-state") === "closed"
            ? "leaving"
            : "entering",
      });
    }
    return style;
  });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function finish(dialog: HTMLElement) {
  expect(dialog.getAttribute("data-state")).toBe("closed");
  expect(dialog.hasAttribute("inert")).toBe(true);
  const event = new Event("animationend", { bubbles: true });
  Object.defineProperty(event, "animationName", { value: "leaving" });
  fireEvent(dialog, event);
}

it("keeps a successful creation valid through exit and clears only the submitted draft", async () => {
  render(<Create />);
  const button = screen.getByRole("button", { name: "New report" });
  const edit = screen.getByRole("button", { name: "Edit Weekly review" });
  fireEvent.click(edit);
  const editor = screen.getByRole("dialog");
  fireEvent.change(within(editor).getByRole("textbox"), {
    target: { value: "Unsaved edit" },
  });
  fireEvent.keyDown(editor, { key: "Escape" });
  // Reopen for another operation while the old dialog is still leaving.
  fireEvent.click(button);
  const dialog = screen.getByRole("dialog");
  const field = within(dialog).getByRole("textbox");
  fireEvent.change(field, { target: { value: "May notes" } });
  fireEvent.click(
    within(dialog).getByRole("button", { name: "Create report" }),
  );
  expect(field.isConnected).toBe(true);
  expect(field).toHaveProperty("value", "May notes");
  expect(field.getAttribute("aria-invalid")).toBe("false");
  finish(dialog);
  await screen.findByRole("button", { name: "Edit May notes" });
  fireEvent.click(edit);
  expect(screen.getByDisplayValue("Unsaved edit")).toBeDefined();
});

it("ignores reactivation during save and reopens with the committed report title", async () => {
  render(<Create />);
  const edit = screen.getByRole("button", { name: "Edit Weekly review" });
  fireEvent.click(edit);
  const dialog = screen.getByRole("dialog");
  fireEvent.change(within(dialog).getByRole("textbox"), {
    target: { value: "May notes" },
  });
  fireEvent.click(within(dialog).getByRole("button", { name: "Save changes" }));
  fireEvent.click(edit);
  finish(dialog);
  fireEvent.click(
    await screen.findByRole("button", { name: "Edit May notes" }),
  );
  expect(screen.getByRole("textbox")).toHaveProperty("value", "May notes");
});

it("does not reopen a completed removal when its trigger fires during exit", async () => {
  render(<Confirmation />);
  const remove = screen.getByRole("button", { name: "Delete draft" });
  fireEvent.click(remove);
  const dialog = screen.getByRole("dialog");
  fireEvent.click(
    within(dialog).getByRole("button", { name: "Move to Trash" }),
  );
  fireEvent.click(remove);
  finish(dialog);
  await screen.findByRole("button", { name: "Restore draft" });
  expect(screen.queryByRole("dialog")).toBeNull();
});

it.each(["Cancel", "Retry"])(
  "keeps a failed edit visible through %s exit",
  async (action) => {
    render(<Recover />);
    const opener = screen.getByRole("button", { name: "Edit report" });
    fireEvent.click(opener);
    const dialog = screen.getByRole("dialog");
    const field = within(dialog).getByRole("textbox");
    fireEvent.change(field, { target: { value: "New draft" } });
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Save changes" }),
    );
    const failure = within(dialog).getByRole("alert");
    const exitAction = within(dialog).getByRole("button", { name: action });
    if (action === "Retry") {
      fireEvent.click(exitAction);
      expect(dialog.getAttribute("data-state")).toBe("open");
      expect(within(dialog).getByRole("alert")).toBe(failure);
    }
    fireEvent.click(exitAction);
    expect(failure.isConnected).toBe(true);
    expect(field).toHaveProperty("value", "New draft");
    finish(dialog);
    await waitFor(() => expect(dialog.isConnected).toBe(false));
    fireEvent.click(opener);
    expect(
      screen.getByDisplayValue(
        action === "Cancel" ? "Weekly review" : "New draft",
      ),
    ).toBeDefined();
    expect(screen.queryByRole("alert")).toBeNull();
  },
);

it("keeps both the current title and untrimmed draft through a review exit", () => {
  render(<Review />);
  fireEvent.click(screen.getByRole("button", { name: "Review draft" }));
  const dialog = screen.getByRole("dialog");
  const field = within(dialog).getByRole("textbox");
  fireEvent.change(field, { target: { value: "  New draft  " } });
  fireEvent.click(within(dialog).getByRole("button", { name: "Save changes" }));
  expect(field).toHaveProperty("value", "  New draft  ");
  expect(dialog.textContent).toContain("Current title · Release notes");
  finish(dialog);
});

it("keeps the invalid popover draft during Cancel and restores its saved label after exit", async () => {
  render(<Placement />);
  const open = screen.getByRole("button", { name: "Edit label" });
  fireEvent.click(open);
  const input = screen.getByRole("textbox", { name: "Label" });
  const panel = screen.getByRole("dialog");
  fireEvent.change(input, { target: { value: "" } });
  fireEvent.click(within(panel).getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(panel.hasAttribute("inert")).toBe(true));
  expect(input).toHaveProperty("value", "");
  expect(input.getAttribute("aria-invalid")).toBe("true");
  finish(panel);
  await waitFor(() => expect(panel.isConnected).toBe(false));
  fireEvent.click(open);
  expect(screen.getByDisplayValue("Draft")).toBeDefined();
});
