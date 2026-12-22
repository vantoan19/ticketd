// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { App } from "@/app/App";
import { ChatClientContext } from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import { bridgeDefault } from "@/test/bridge-defaults";
import { planWorkFixture } from "@/test/plan-work-fixture";

class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
window.ResizeObserver = ResizeObserverStub;
Element.prototype.scrollIntoView = () => {};
Object.defineProperty(window, "matchMedia", {
  value: () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  }),
});

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const plan = { id: "release", name: "Launch", archived: false, purpose: "" };
const member = (
  number: number,
  title: string,
  status: string,
  availability: "Ready" | "Blocked" | null = null,
  prerequisites: { reference: string; title: string; status: string }[] = [],
  parent: { reference: string; title: string } | null = null,
  updated_at = "2026-11-28T01:00:00Z",
) => ({
  id: `ticket-${number}`,
  reference: `T-${number}`,
  title,
  status,
  availability,
  prerequisites: prerequisites.map((blocker) => ({
    reference: blocker.reference,
    title: blocker.title,
    status: blocker.status,
    unresolved: true,
    trashed: false,
  })),
  parent: parent && {
    reference: parent.reference,
    title: parent.title,
    trashed: false,
  },
  updated_at,
  body: "",
  trashed: false,
  tags: [],
  children: [],
  project_id: null,
  plan_id: plan.id,
});

type Member = ReturnType<typeof member>;
type Update = {
  activity_id: string;
  brief: { text: string; truncated: boolean };
  reported_at: string;
  updated_at: string;
  editing_agent: string | null;
  supporting_document_id: string | null;
};

async function openPlan(
  members: Member[],
  latest_updates: Record<string, Update> = {},
  facts: { status_since?: Record<string, string>; pull_request?: string } = {},
  ranks?: Parameters<typeof planWorkFixture>[2],
  seed?: Parameters<typeof createMockChatClient>[0],
) {
  const count = (status: string) =>
    members.filter((ticket) => ticket.status === status).length;
  invoke.mockImplementation(
    async (
      command: string,
      args?: { reference?: string; projection?: string },
    ) => {
      switch (command) {
        case "list_plans":
          return [plan];
        case "plan_dependency_graph":
          return {
            nodes: members.map((ticket) => ({ ...ticket, boundary: false })),
            edges: [],
            max_nodes: 50,
            max_depth: 1,
            max_edges: 300,
            max_work: 3000,
            omitted_neighbors: false,
            omitted_edges: false,
            truncated: false,
          };
        case "show_plan":
          return {
            plan,
            members,
            work: planWorkFixture(members, null, ranks),
            latest_updates,
            status_since: Object.fromEntries(
              members.map((ticket) => [ticket.reference, ticket.updated_at]),
            ),
            ...facts,
            counts: {
              todo: count("Todo"),
              in_review: count("In review"),
              in_progress: count("In progress"),
              done: count("Done"),
              canceled: count("Canceled"),
              duplicate: count("Duplicate"),
            },
          };
        case "open_plan_pull_request":
          return null;
        case "show_ticket":
          return members.find((ticket) => ticket.reference === args?.reference);
        case "find_tickets_with_updates":
          return args?.projection ? { items: [], omitted: false } : [];
        default:
          return bridgeDefault(command);
      }
    },
  );
  const client = createMockChatClient(seed ?? { chats: [] });
  const create = vi.spyOn(client, "createChat");
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Launch" }));
  return {
    overview: await screen.findByRole("region", { name: "Launch" }),
    create,
  };
}

afterEach(() => {
  cleanup();
  invoke.mockReset();
  vi.restoreAllMocks();
});

test("Plan actions opens the dependency editor and Back returns to the Plan actions button", async () => {
  await openPlan([member(31, "Write the notes", "In progress")]);
  const user = userEvent.setup();
  const actions = screen.getByRole("button", { name: "Plan actions" });
  actions.focus();
  await user.keyboard("{Enter}");
  const manage = await screen.findByRole("menuitem", {
    name: "Manage dependencies…",
  });
  manage.focus();
  await user.keyboard("{Enter}");
  expect(
    await screen.findByRole("list", { name: "Plan tickets" }),
  ).toBeTruthy();
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Back to Launch" }),
  );

  await user.keyboard("{Enter}");
  expect(
    screen.queryByRole("region", { name: "Plan dependencies" }),
  ).toBeNull();
  expect(document.activeElement).toBe(actions);
  expect(screen.getByRole("heading", { name: "Launch" })).toBeTruthy();
});

test("right-clicking a ticket row opens the ticket menu without opening the ticket", async () => {
  const { overview } = await openPlan([
    member(31, "Write the notes", "In progress"),
  ]);
  const row = overview
    .querySelector<HTMLElement>('[data-overview-reference="T-31"]')!
    .closest("li")!;
  fireEvent.contextMenu(row);
  const menu = await screen.findByRole("menu", { name: "T-31 actions" });
  const names = within(menu)
    .getAllByRole("menuitem")
    .map((item) => item.textContent ?? "");
  expect(names.some((name) => name.startsWith("Open"))).toBe(true);
  expect(names.some((name) => name.startsWith("Status"))).toBe(true);
  expect(names.some((name) => name.startsWith("Plan"))).toBe(true);
  expect(row.getAttribute("data-ctx-target")).toBe("row");
  expect(screen.queryByRole("heading", { name: "Write the notes" })).toBeNull();
  fireEvent.click(within(menu).getAllByRole("menuitem")[0]!);
  expect(
    await screen.findByRole("heading", { name: "Write the notes" }),
  ).toBeTruthy();
});

test("Shift+F10 on a focused ticket row opens its menu", async () => {
  const { overview } = await openPlan([
    member(32, "Review the copy", "In review"),
  ]);
  const button = overview.querySelector<HTMLElement>(
    '[data-overview-reference="T-32"]',
  )!;
  button.focus();
  fireEvent.keyDown(button, { key: "F10", shiftKey: true });
  expect(
    await screen.findByRole("menu", { name: "T-32 actions" }),
  ).toBeTruthy();
});

test("pressing s on a focused Plan Overview row opens the Status command for that ticket", async () => {
  const { overview } = await openPlan([
    member(31, "Write the notes", "In progress"),
  ]);
  const button = overview.querySelector<HTMLElement>(
    '[data-overview-reference="T-31"]',
  )!;
  button.focus();
  fireEvent.keyDown(button, { key: "s" });
  expect(await screen.findByText("Status of T-31")).toBeTruthy();
});
