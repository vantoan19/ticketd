// @vitest-environment jsdom
import { act, cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { TicketDetails } from "./TicketDetails";
import {
  clearMainObjectViewMemory,
  writeDetailsPreference,
} from "@/features/tabs/record-tab-navigation";
import { mainObjectKey } from "@/features/tabs/tabs-storage";
import { TestReads } from "@/lib/workspace-reads/testing";
import type { Ticket } from "@/lib/api/client";
import { bridgeDefault, unknownCommands } from "@/test/bridge-defaults";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);
vi.mock("@uiw/react-codemirror", () => ({ default: () => null }));

// The pane width is the only input: tests set it through the observer.
let callbacks: ResizeObserverCallback[] = [];
window.ResizeObserver = class {
  constructor(callback: ResizeObserverCallback) {
    callbacks.push(callback);
  }
  observe() {}
  unobserve() {}
  disconnect() {}
};
function resizePane(width: number) {
  act(() => {
    for (const callback of callbacks)
      callback(
        [{ contentRect: { width } } as ResizeObserverEntry],
        {} as ResizeObserver,
      );
  });
}
Element.prototype.scrollIntoView = () => {};

const changes: object[] = [];
let following = false;
let reminder: string | null = null;
beforeEach(() => {
  clearMainObjectViewMemory();
  callbacks = [];
  following = false;
  reminder = null;
  changes.length = 0;
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "show_ticket") return ticket;
    if (command === "is_following") return following;
    if (command === "reminder") return reminder;
    if (command === "set_following") {
      following = (args as { following: boolean }).following;
      return null;
    }
    if (command === "change_ticket") {
      changes.push(args as object);
      return { ...ticket, project_id: "p1" };
    }
    return bridgeDefault(command, args as { reference?: string });
  });
});
afterEach(() => {
  cleanup();
  bridge.invoke.mockReset();
  expect(unknownCommands.splice(0)).toEqual([]);
});

const ticket: Ticket = {
  id: "1",
  reference: "T-KQ1",
  title: "Ship the rail",
  body: "A description to read.",
  status: "In progress",
  trashed: false,
  tags: ["release"],
  project_id: null,
  plan_id: null,
  availability: "Ready",
  parent: null,
  children: [],
  prerequisites: [],
};
function renderDetails(
  record = ticket,
  signal?: ReturnType<typeof fakeChangeSignal>,
) {
  render(
    <TestReads primed={{ ticket: record }} {...(signal && { signal })}>
      <TicketDetails
        mention={null}
        selected={record.reference}
        expanded={false}
        onExpand={vi.fn()}
        onReturn={vi.fn()}
        setSelected={vi.fn()}
        opened={[record.reference]}
        onMentionReady={vi.fn()}
        onClearMention={vi.fn()}
        projects={[{ id: "p1", name: "Web portal" } as never]}
        plans={[]}
        position={{ index: 2, total: 11 }}
        onAdjacent={vi.fn()}
      />
    </TestReads>,
  );
}

test("Details opens by default with the property card, and the page drops its chip bar", async () => {
  renderDetails();
  resizePane(1400);
  const details = await screen.findByRole("complementary", {
    name: "Ticket details",
  });
  // The ticket's property card.
  expect(
    within(details).getByRole("button", { name: /Add property/ }),
  ).toBeTruthy();
  expect(
    within(details).getByRole("button", { name: "Status: In progress" }),
  ).toBeTruthy();
  expect(
    within(details).getByRole("button", { name: /Tags: release/ }),
  ).toBeTruthy();
  // The page itself drops its chip bar: the only properties are in Details.
  expect(
    screen
      .queryAllByRole("group", { name: "Ticket properties" })
      .filter((group) => !details.contains(group)),
  ).toHaveLength(0);
  expect(
    screen.queryByRole("button", { name: "Add ticket property" }),
  ).toBeNull();
});

test("closing Details brings the chip bar back", async () => {
  writeDetailsPreference(mainObjectKey("ticket", "T-KQ1"), false);
  renderDetails();
  resizePane(1400);
  expect(
    await screen.findByRole("group", { name: "Ticket properties" }),
  ).toBeTruthy();
  expect(
    screen.queryByRole("complementary", { name: "Ticket details" }),
  ).toBeNull();
});
