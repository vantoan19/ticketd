// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { EditorUnderTest } from "@/features/automations/testing";
import type {
  AutomationDefinition,
  AutomationStep,
  AutomationTrigger,
} from "@/features/automations/client";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
window.DOMMatrixReadOnly = class {
  m22 = 1;
} as unknown as typeof DOMMatrixReadOnly;

beforeEach(() => {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "list_projects") return [];
    throw new Error(`unexpected command ${command}`);
  });
});
afterEach(cleanup);

const nothing = () => {};
/** The definition as last saved. */
let saved: AutomationDefinition | undefined;
const open = async (
  steps: AutomationStep[],
  trigger: AutomationTrigger = { kind: "tag_added", tag: "ready-for-testing" },
) => {
  saved = undefined;
  render(
    <EditorUnderTest
      automation={{
        id: "automation-1",
        name: "Verify on staging",
        trigger,
        conditions: [],
        steps,
        enabled: false,
        arrived_off: false,
        problems: [],
        has_ticket: true,
      }}
      agents={[]}
      expanded={false}
      single={false}
      onExpand={nothing}
      onReturn={nothing}
      onClose={nothing}
      onSaved={(definition) => (saved = definition)}
      onSetEnabled={nothing}
      onStopAndTurnOff={nothing}
      onDelete={nothing}
      onDuplicate={nothing}
      onCreateAgent={vi.fn()}
      onSaveAgent={() => new Promise(() => {})}
      onDeleteAgent={nothing}
      onFail={nothing}
      onRead={nothing}
      openRun={null}
      onOpenRun={nothing}
    />,
  );
  return screen.findByRole("application", { name: "Steps" });
};
/** A button by its name. A card's name goes on to say where it is on its path. */
const button = (within_: HTMLElement, name: string) =>
  within(within_).getByRole("button", {
    name: (accessible) =>
      accessible === name || accessible.startsWith(`${name}, `),
  });

const CLOSE: AutomationStep = {
  id: "close",
  kind: "change_ticket",
  change: { action: "set_status", status: "Done" },
  on_failure: null,
};
const CHECK: AutomationStep = {
  id: "check",
  kind: "if",
  checks: [{ kind: "tag", tag: "verified", has: true }],
  yes: [],
  no: [],
};
const TRIGGER_CARD = "When a tag is added: ready-for-testing";
const CLOSE_CARD = "Change ticket: Set status to Done";
const CHECK_CARD = "If: Ticket has tag verified";

const menuItems = (menu: HTMLElement) =>
  within(menu)
    .getAllByRole("menuitem")
    .map((item) => item.textContent);

test("right-clicking a step offers Add failure path and Delete step… with its key, and rings the card", async () => {
  const steps = await open([CLOSE]);
  const card = button(steps, CLOSE_CARD);
  fireEvent.contextMenu(card);

  const menu = screen.getByRole("menu", { name: `${CLOSE_CARD} actions` });
  expect(menuItems(menu)).toEqual(["Add failure path", "Delete step…⌫"]);
  expect(within(menu).getAllByRole("separator")).toHaveLength(1);
  expect(card.getAttribute("data-ctx-target")).toBe("card");

  fireEvent.click(
    within(menu).getByRole("menuitem", { name: "Add failure path" }),
  );
  await waitFor(() =>
    expect(saved?.steps).toMatchObject([{ id: "close", on_failure: [] }]),
  );
  // Once added the same menu offers to remove it.
  fireEvent.contextMenu(button(steps, CLOSE_CARD));
  expect(
    menuItems(screen.getByRole("menu", { name: `${CLOSE_CARD} actions` })),
  ).toEqual(["Remove failure path", "Delete step…⌫"]);
});

test("Delete step… from the right-click menu asks first, and Shift+F10 opens the menu on a focused step", async () => {
  const steps = await open([CLOSE]);
  const card = button(steps, CLOSE_CARD);
  card.focus();
  fireEvent.keyDown(card, { key: "F10", shiftKey: true });
  const menu = await screen.findByRole("menu");
  fireEvent.click(within(menu).getByRole("menuitem", { name: "Delete step…" }));

  const confirm = await screen.findByRole("dialog", { name: "Delete step?" });
  expect(saved).toBeUndefined();
  fireEvent.click(within(confirm).getByRole("button", { name: "Delete" }));
  await waitFor(() => expect(saved?.steps).toEqual([]));
});

test("Backspace on a focused step asks to delete it, as the menu's key says", async () => {
  const steps = await open([CLOSE]);
  fireEvent.keyDown(button(steps, CLOSE_CARD), { key: "Backspace" });
  expect(
    await screen.findByRole("dialog", { name: "Delete step?" }),
  ).toBeTruthy();
});

test("an If has only Delete step… and the trigger offers Change trigger over the same choices as its menu", async () => {
  const steps = await open([CHECK]);
  fireEvent.contextMenu(button(steps, CHECK_CARD));
  expect(
    menuItems(screen.getByRole("menu", { name: `${CHECK_CARD} actions` })),
  ).toEqual(["Delete step…⌫"]);
  fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });

  fireEvent.contextMenu(button(steps, TRIGGER_CARD));
  const menu = await screen.findByRole("menu", {
    name: `${TRIGGER_CARD} actions`,
  });
  const change = within(menu).getByRole("menuitem", { name: "Change trigger" });
  fireEvent.keyDown(change, { key: "ArrowRight" });
  const sub = await screen.findByRole("menu", { name: "Change trigger" });
  expect(within(sub).getByText("A ticket changes")).toBeTruthy();
  fireEvent.click(within(sub).getByRole("menuitem", { name: /When I run it/ }));
  await waitFor(() =>
    expect(saved?.trigger).toMatchObject({ kind: "by_hand" }),
  );
});
