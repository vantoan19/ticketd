// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { AutomationsView } from "@/features/automations/AutomationsView";
import type {
  Automation,
  AutomationDefinition,
} from "@/features/automations/client";
import { fakeStored } from "@/features/automations/fake-core";
import { ChatClientContext } from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import { renderWithReads } from "@/test/render-with-reads";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
window.DOMMatrixReadOnly = class {
  m22 = 1;
} as unknown as typeof DOMMatrixReadOnly;

/** The fake Workspace: one Automation, changed by the commands the page sends. */
let stored: Automation;
const saved = () => stored.steps as Record<string, unknown>[];
beforeEach(() => {
  stored = {
    id: "automation-1",
    name: "Verify on staging",
    trigger: { kind: "tag_added", tag: "ready-for-testing" },
    conditions: [],
    steps: [],
    enabled: false,
    arrived_off: false,
    problems: [],
    has_ticket: true,
  };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const { definition, text, tag } = (args ?? {}) as {
      definition?: AutomationDefinition;
      text?: string;
      tag?: string | null;
    };
    switch (command) {
      case "automation_list":
        return [stored];
      case "automation_run_list_all":
        return [];
      case "automation_agent_list":
        return [];
      case "automation_update":
        stored = fakeStored(stored, definition ?? {});
        return stored;
      // The core fills the fields in; here every field reads as the same ticket.
      case "automation_text_preview":
        return (text ?? "")
          .replaceAll("{{ticket.reference}}", "T-ZB5")
          .replaceAll("{{event.tag}}", tag ?? "");
      case "automation_run_list":
        return [];
      case "automation_run_get": {
        const now = new Date().toISOString();
        const { enabled, arrived_off, problems, id, ...definition } = stored;
        void [enabled, arrived_off, problems];
        return {
          id: "run-7",
          automation_id: id,
          status: "completed",
          reason: null,
          needs_you: false,
          answer: null,
          automation_deleted: false,
          ticket: { id: "t-1", reference: "T-ZB5", title: "Fix login" },
          created_at: now,
          started_at: now,
          ended_at: now,
          definition,
          steps: stored.steps.map((step) => ({
            step_id: step.id,
            status: "completed",
            reason: null,
            chat_id: null,
            chat_owned: false,
            started_at: now,
            ended_at: now,
          })),
        };
      }
      default:
        throw new Error(`unexpected command ${command}`);
    }
  });
});
afterEach(cleanup);

const open = async (trigger?: Automation["trigger"]) => {
  if (trigger) stored = fakeStored(stored, { trigger });
  renderWithReads(
    <ChatClientContext value={createMockChatClient()}>
      <AutomationsView />
    </ChatClientContext>,
  );
  const rows = await screen.findByRole("list", { name: "Automations" });
  fireEvent.click(within(rows).getAllByRole("button")[0]!);
  return screen.findByRole("application", { name: "Steps" });
};
/** Opens the menu a button carries and chooses an item from it. */
const choose = async (button: HTMLElement, item: RegExp) => {
  fireEvent.keyDown(button, { key: "Enter" });
  fireEvent.click(await screen.findByRole("menuitem", { name: item }));
};
const add = (steps: HTMLElement, kind: RegExp) =>
  choose(within(steps).getByRole("button", { name: /^Add a step/ }), kind);

test("a Change ticket step is added from the + and says on its card what it changes", async () => {
  const steps = await open();

  await add(steps, /Change ticket/);
  const panel = await screen.findByRole("complementary", {
    name: "Change ticket",
  });
  fireEvent.change(within(panel).getByLabelText("Tag"), {
    target: { value: "Needs-Fix" },
  });

  await waitFor(() =>
    expect(saved()).toMatchObject([
      {
        kind: "change_ticket",
        change: { action: "add_tag", tag: "needs-fix" },
      },
    ]),
  );
  expect(
    within(steps).getByRole("button", {
      name: /^Change ticket: Add tag needs-fix, /,
    }),
  ).toBeTruthy();
});

test("a field is inserted into a message as a named chip, saved as a plain reference, and previewed with a recent ticket", async () => {
  const steps = await open();

  await add(steps, /Notify me/);
  const panel = await screen.findByRole("complementary", { name: "Notify me" });
  const message = within(panel).getByRole("textbox", { name: "Message" });
  message.textContent = "Verified ";
  fireEvent.input(message);
  await choose(
    within(panel).getByRole("button", { name: "Insert field" }),
    /Ticket reference/,
  );
  await choose(
    within(panel).getByRole("button", { name: "Insert field" }),
    /Tag from the event/,
  );

  // The person reads names; the record holds references, resolved at run time.
  expect(message.textContent).toBe(
    "Verified Ticket referenceTag from the event",
  );
  await waitFor(() =>
    expect(saved()).toMatchObject([
      {
        kind: "notify",
        text: "Verified {{ticket.reference}}{{event.tag}}",
        opens: "ticket",
      },
    ]),
  );
  const preview = within(panel).getByRole("group", { name: "Preview" });
  await waitFor(() =>
    expect(preview.textContent).toContain("Verified T-ZB5ready-for-testing"),
  );
  expect(preview.textContent).toContain("Verify on staging");
  // The card names the fields too.
  expect(
    within(steps).getByRole("button", {
      name: /^Notify me: Verified \[reference\]\[tag\], /,
    }),
  ).toBeTruthy();

  fireEvent.click(within(panel).getByRole("radio", { name: "The run" }));
  await waitFor(() => expect(saved()).toMatchObject([{ opens: "run" }]));
});

test("a notification that opens the run shows that run, with what each step did and how it ended", async () => {
  stored = {
    ...stored,
    steps: [
      {
        id: "done",
        kind: "change_ticket",
        change: { action: "set_status", status: "Done" },
      },
      {
        id: "tell",
        kind: "notify",
        text: "{{ticket.reference}} is done",
        opens: "run",
      },
    ],
  };
  renderWithReads(
    <ChatClientContext value={createMockChatClient()}>
      <AutomationsView openRun={{ id: "run-7", key: 1 }} />
    </ChatClientContext>,
  );

  const steps = await screen.findByRole("application", { name: /Steps/ });
  expect(
    within(steps).getByRole("button", {
      name: /^Change ticket: Set status to Done, .*Completed$/,
    }),
  ).toBeTruthy();
  expect(
    within(steps).getByRole("button", {
      name: /^Notify me: \[reference\] is done, .*Completed$/,
    }),
  ).toBeTruthy();
});

test("Change ticket is unavailable, with the reason, when the Automation does not start from a ticket", async () => {
  const steps = await open({ kind: "by_hand" });

  fireEvent.keyDown(
    within(steps).getByRole("button", { name: /^Add a step/ }),
    { key: "Enter" },
  );

  const item = await screen.findByRole("menuitem", { name: /Change ticket/ });
  expect(item.getAttribute("aria-disabled")).toBe("true");
  expect(item.textContent).toContain("Needs a ticket");
  expect(
    screen
      .getByRole("menuitem", { name: /Notify me/ })
      .getAttribute("aria-disabled"),
  ).toBeNull();
});
