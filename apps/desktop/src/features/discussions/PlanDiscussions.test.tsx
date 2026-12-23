// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { discussions, type Discussion } from "@/lib/api/discussions";
import { forgetKept } from "./kept";
import { PlanDiscussions } from "./PlanDiscussions";

vi.mock("@/lib/api/discussions", () => ({
  discussions: {
    seen: vi.fn(async () => {}),
    list: vi.fn(),
    thread: vi.fn(),
    start: vi.fn(),
    reply: vi.fn(),
    setResolved: vi.fn(),
    relocate: vi.fn(),
  },
}));

vi.mock("@/lib/api/agent-requests", () => ({
  agentRequests: { list: vi.fn(async () => []) },
}));
vi.mock("@/features/agents/client", () => ({
  agentsClient: { list: vi.fn(async () => []) },
}));

const discussion = (
  id: string,
  body: string,
  patch: Partial<Discussion> = {},
): Discussion => ({
  id,
  source: { kind: "plan", id: "plan-1" },
  anchor: null,
  file: null,
  outcomes: [],
  anchor_state: { state: "whole" },
  resolved_at: null,
  created_at: "2026-01-01T00:00:00.000Z",
  updated_at: "2026-01-01T00:00:00.000Z",
  entry_count: 1,
  first_entry: {
    id: `${id}-1`,
    discussion_id: id,
    parent_id: null,
    body,
    editing_agent: null,
    created_at: "2026-01-01T00:00:00.000Z",
    updated_at: "2026-01-01T00:00:00.000Z",
  },
  ...patch,
});

const requirement = discussion("d2", "What if payment succeeded?", {
  source: { kind: "document", id: "spec" },
  anchor: {
    quote: "Retry automatically",
    original_quote: "Retry automatically",
    prefix: "",
    suffix: "",
    position: 0,
    revision: "r",
  },
  anchor_state: { state: "attached", occurrence: 0 },
});

const page = (...items: Discussion[]) => ({
  discussions: items,
  next_offset: null,
});

/** The Plan has one comment of its own; `onSpec` is what its spec has. */
const listed = (onSpec: Discussion) =>
  vi
    .mocked(discussions.list)
    .mockImplementation(async ({ kind }) =>
      kind === "plan"
        ? page(discussion("d1", "Is this the right order?"))
        : page(onSpec),
    );

const openSpec = vi.fn();
const show = (props: Partial<Parameters<typeof PlanDiscussions>[0]> = {}) =>
  render(
    <PlanDiscussions
      planId="plan-1"
      spec={{ id: "spec", heading: "Payments spec", trashed: false }}
      readOnly={false}
      onOpenSpec={openSpec}
      {...props}
    />,
  );

const open = async () =>
  fireEvent.click(await screen.findByRole("button", { name: /^Comments/ }));

beforeEach(() => {
  listed(requirement);
  vi.mocked(discussions.start).mockResolvedValue(
    discussion("d3", "Who owns this?"),
  );
});

afterEach(() => {
  cleanup();
  forgetKept();
  vi.clearAllMocks();
});

describe("Plan discussions", () => {
  it("shows the Plan's comments and those on its spec, counted together", async () => {
    show();

    await screen.findByRole("button", { name: "Comments (2)" });
    expect(screen.queryByText("Is this the right order?")).toBeNull();
    await open();

    screen.getByText("Is this the right order?");
    const spec = screen.getByRole("region", { name: "On Payments spec" });
    within(spec).getByText("What if payment succeeded?");
    within(spec).getByText("Retry automatically");
    expect(discussions.list).toHaveBeenCalledWith(
      { kind: "document", id: "spec" },
      false,
      undefined,
    );
    fireEvent.click(within(spec).getByRole("button", { name: "Show passage" }));
    expect(openSpec).toHaveBeenCalled();
  });

  it("reads the Plan's and the spec's answers in their Chats once shown", async () => {
    show();
    await screen.findByRole("button", { name: "Comments (2)" });
    expect(discussions.seen).not.toHaveBeenCalled();

    await open();

    await waitFor(() => expect(discussions.seen).toHaveBeenCalledWith(["d2"]));
    expect(discussions.seen).toHaveBeenCalledWith(["d1"]);
  });

  it("comments on the whole Plan", async () => {
    show({ spec: null });
    await open();
    fireEvent.change(screen.getByRole("textbox", { name: "New comment" }), {
      target: { value: "Who owns this?" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Comment" }));

    await waitFor(() =>
      expect(discussions.start).toHaveBeenCalledWith(
        { kind: "plan", id: "plan-1" },
        null,
        "Who owns this?",
        expect.any(String),
      ),
    );
    expect(discussions.list).not.toHaveBeenCalledWith(
      expect.objectContaining({ kind: "document" }),
      expect.anything(),
      undefined,
    );
  });

  it("resolves a requirement's discussion from the Plan", async () => {
    show();
    await open();
    const spec = screen.getByRole("region", { name: "On Payments spec" });
    fireEvent.click(within(spec).getByRole("button", { name: "Resolve" }));

    await waitFor(() =>
      expect(discussions.setResolved).toHaveBeenCalledWith(
        "d2",
        true,
        expect.any(String),
      ),
    );
  });

  it("points a changed passage back to the spec", async () => {
    listed({ ...requirement, anchor_state: { state: "missing" } });
    show();
    await open();
    const spec = screen.getByRole("region", { name: "On Payments spec" });

    within(spec).getByText("Source changed");
    expect(
      within(spec).queryByRole("button", { name: "Move to selection" }),
    ).toBeNull();
    fireEvent.click(within(spec).getByRole("button", { name: "Open spec" }));
    expect(openSpec).toHaveBeenCalled();
  });

  it("reads an archived Plan's comments without writing", async () => {
    show({ readOnly: true });
    await open();

    screen.getByText("Is this the right order?");
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(
      within(screen.getByRole("list", { name: "On the Plan" })).queryByRole(
        "button",
        { name: "Resolve" },
      ),
    ).toBeNull();
  });
});
