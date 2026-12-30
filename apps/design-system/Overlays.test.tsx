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
import * as contextMenus from "@/components/ui/context-menu.stories";
import * as menus from "@/components/ui/dropdown-menu.stories";
import * as confirm from "@/components/ui/confirm-popover.stories";
import * as compactPopovers from "@/components/ui/compact-popover.stories";
import * as popovers from "@/components/ui/popover.stories";
import * as sheets from "@/components/ui/sheet.stories";
import * as dialogs from "@/components/ui/dialog-shell.stories";
import * as commands from "@/components/ui/command.stories";

const { Inspect } = composeStories(sheets);
const { Confirmation, Form } = composeStories(dialogs);
const { Search } = composeStories(commands);
const { Placement } = composeStories(popovers);
const { ReportExportsList } = composeStories(compactPopovers);
const { Remove } = composeStories(confirm);
afterEach(cleanup);

it("opens destructive confirmation on Cancel and returns to the trigger on Escape", async () => {
  const user = userEvent.setup();
  render(<Remove />);
  const trigger = screen.getByRole("button", { name: "Remove link" });
  await user.tab();
  await user.keyboard("{Enter}");
  expect(
    screen.getByRole("alertdialog", { name: "Remove link?" }),
  ).toBeDefined();
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Cancel" }),
  );
  await user.keyboard("{Escape}");
  await waitFor(() => expect(document.activeElement).toBe(trigger));
  expect(screen.queryByRole("alertdialog")).toBeNull();
});

it("keeps an anchored form draft through Escape and applies it on request", async () => {
  const user = userEvent.setup();
  render(<Placement />);
  const opener = screen.getByRole("button", { name: "Edit label" });
  await user.click(opener);
  const input = screen.getByRole("textbox", { name: "Label" });
  expect(document.activeElement).toBe(input);
  await user.clear(input);
  await user.type(input, "Publish");
  await user.keyboard("{Escape}");
  await waitFor(() => expect(document.activeElement).toBe(opener));
  expect(screen.getByRole("status").textContent).toBe("Draft");
  await user.keyboard("{Enter}");
  expect(screen.getByDisplayValue("Publish")).toBe(document.activeElement);
  await user.keyboard("{Enter}");
  await waitFor(() => expect(document.activeElement).toBe(opener));
  expect(screen.getByRole("status").textContent).toBe("Publish");
});

it.each([
  ["Delete draft", Confirmation, "Move draft to Trash?", "Cancel"],
  ["Open details", Inspect, "Report details", "Close"],
] as const)(
  "returns from a modal to %s on Escape",
  async (label, Example, title, safeAction) => {
    const user = userEvent.setup();
    render(<Example />);
    const opener = screen.getByRole("button", { name: label });
    await user.click(opener);
    expect(screen.getByRole("dialog", { name: title })).toBeDefined();
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: safeAction }),
    );
    await user.keyboard("{Escape}");
    await waitFor(() => expect(document.activeElement).toBe(opener));
  },
);

it("filters commands and runs the active option with Enter", async () => {
  const user = userEvent.setup();
  render(<Search />);
  const opener = screen.getByRole("button", { name: "Find a command" });
  await user.click(opener);
  await user.keyboard("missing");
  expect(await screen.findByText("No matching commands")).toBeDefined();
  await user.clear(screen.getByRole("combobox"));
  await user.keyboard("Archive{Enter}");
  await waitFor(() => expect(document.activeElement).toBe(opener));
  expect(screen.getByRole("status").textContent).toBe("Archive report");
});

it("keeps a checkbox menu open and commits a single choice from its submenu", async () => {
  const user = userEvent.setup();
  const { Actions } = composeStories(menus);
  render(<Actions showOptions />);
  const trigger = screen.getByRole("button", { name: "Report actions" });
  trigger.focus();
  await user.keyboard("{Enter}");
  const choice = screen.getByRole("menuitemcheckbox", { name: "Show totals" });
  choice.focus();
  await user.keyboard(" ");
  expect(choice.getAttribute("aria-checked")).toBe("true");
  await user.keyboard("{ArrowDown}{ArrowRight}");
  const recent = screen.getByRole("menuitemradio", { name: "Most recent" });
  expect(recent.getAttribute("aria-checked")).toBe("true");
  await user.keyboard("{ArrowDown}{Enter}");
  await waitFor(() => expect(document.activeElement).toBe(trigger));
  expect(screen.getByRole("status").textContent).toContain("By title");
});
it.each([
  { Example: Form, trigger: "Rename draft", name: "Draft title" },
  { Example: Placement, trigger: "Edit label", name: "Label" },
])(
  "associates an inline error with an invalid $name",
  async ({ Example, trigger, name }) => {
    const user = userEvent.setup();
    render(<Example />);
    await user.click(screen.getByRole("button", { name: trigger }));
    const input = screen.getByRole("textbox", { name });
    await user.clear(input);
    await user.keyboard(" {Enter}");
    expect(input.getAttribute("aria-invalid")).toBe("true");
    const error = screen.getByRole("alert");
    expect(error.textContent).toMatch(/enter/i);
    expect(input.getAttribute("aria-describedby")).toBe(error.id);
    await user.type(input, "New title");
    expect(input.getAttribute("aria-invalid")).toBe("false");
    expect(input.hasAttribute("aria-describedby")).toBe(false);
    expect(screen.queryByRole("alert")).toBeNull();
  },
);

it("opens the report menu by keyboard and the linked ticket menu by right-click", async () => {
  const user = userEvent.setup();
  const { LinkedTicket } = composeStories(contextMenus);
  render(<LinkedTicket />);
  screen.getByRole("button", { name: "Weekly review" }).focus();
  await user.keyboard("{Shift>}{F10}{/Shift}");
  const open = await screen.findByRole("menuitem", { name: "Open report" });
  await waitFor(() => expect(document.activeElement).toBe(open));
  await user.keyboard("{Escape}");
  await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  await user.pointer({
    target: screen.getByRole("button", { name: "T-DS12" }),
    keys: "[MouseRight]",
  });
  await user.click(
    await screen.findByRole("menuitem", { name: "Open beside" }),
  );
  expect(
    await screen.findByText("Opened T-DS12 beside Weekly review"),
  ).toBeDefined();
});

it.each(["{Enter}", " ", "pointer"])(
  "reveals the clipped export on initial keyboard focus (%s)",
  async (activation) => {
    const user = userEvent.setup();
    const details =
      "Combining the public summary, usage reports and notes into a single PDF";
    render(<ReportExportsList />);
    const opener = screen.getByRole("button", { name: "Report exports" });
    // Simulate the label clipping that the browser layout produces.
    const width = vi.spyOn(HTMLElement.prototype, "scrollWidth", "get");
    width.mockImplementation(function (this: HTMLElement) {
      return this.textContent === `Quarterly review${details}` ? 400 : 0;
    });
    try {
      await user.tab();
      expect(document.activeElement).toBe(opener);
      if (activation === "pointer") await user.click(opener);
      else await user.keyboard(activation);

      const list = within(
        screen.getByRole("dialog", { name: "Report exports" }),
      );
      expect(document.activeElement).toBe(
        list.getByRole("button", { name: /^Quarterly review/ }),
      );
      if (activation === "pointer") {
        expect(screen.queryByRole("tooltip")).toBeNull();
      } else {
        expect((await screen.findByRole("tooltip")).textContent).toBe(
          `Quarterly review · ${details}`,
        );
      }
    } finally {
      width.mockRestore();
    }
  },
);

it("inspects or stops one report export and folds the finished exports", async () => {
  const user = userEvent.setup();
  render(<ReportExportsList />);
  const opener = screen.getByRole("button", { name: "Report exports" });
  await user.click(opener);
  const list = within(screen.getByRole("dialog", { name: "Report exports" }));
  const finished = list.getByRole("button", { name: "15 finished" });
  expect(list.queryByRole("button", { name: "Report 15" })).toBeNull();
  const stop = list.getByRole("button", { name: "Stop Quarterly review" });
  stop.focus();
  await user.keyboard("{ArrowDown}");
  expect(document.activeElement).toBe(finished);
  await user.keyboard("{Enter}");
  expect(list.getByRole("button", { name: "Report 15" })).toBeTruthy();
  stop.focus();
  await user.keyboard("{Enter}");
  expect(screen.getByRole("status").textContent).toBe(
    "Stopped Quarterly review",
  );
  expect(document.activeElement).toBe(finished);
  await user.click(list.getByRole("button", { name: "Report 15" }));
  expect(screen.getByRole("status").textContent).toBe("Opened Report 15");
  await user.keyboard("{Escape}");
  await waitFor(() => expect(document.activeElement).toBe(opener));
});
