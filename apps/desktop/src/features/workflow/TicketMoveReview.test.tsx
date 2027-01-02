// @vitest-environment jsdom
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { TestReads } from "@/lib/workspace-reads/testing";
import { TicketMoveReview } from "./TicketMoveReview";
import { useTicketMoveController } from "./ticket-move-controller";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
Element.prototype.hasPointerCapture ??= () => false;
Element.prototype.scrollIntoView ??= () => {};
afterEach(() => {
  cleanup();
  invoke.mockReset();
});

test("a ticket move reviews the core's grouped status choices against its current basis", async () => {
  const chosen = {
    id: "triage",
    name: "Needs triage",
    kind: "Todo",
    color: "neutral",
  };
  const done = { id: "fixed", name: "Fixed", kind: "Done", color: "green" };
  const applied = { kind: "applied", change: "moved-together", tickets: [] };
  const reported = vi.fn();
  invoke.mockImplementation(async (command, args) => {
    if (command === "workflow_setup")
      return { ticket_types: [], workflows: [] };
    if (command !== "change_tickets") throw new Error(`Unexpected ${command}`);
    if (args.request.basis) return applied;
    return {
      kind: "asks",
      basis: "tickets-before",
      notes: {
        stops: [{ agent: "Tess", ticket: "T-UI1" }],
        keeps: 1,
        dropped_fields: ["Severity", "Environment"],
        added_fields: ["Area"],
      },
      mappings: [
        {
          key: "next-to-bugs",
          source: { ...chosen, id: "next", name: "Next" },
          workflow_id: "bugs",
          count: 2,
          choices: [chosen, done],
          suggested: chosen,
        },
      ],
    };
  });
  function Move() {
    const controller = useTicketMoveController();
    return (
      <>
        <button
          type="button"
          onClick={() =>
            void controller
              .submit({
                tickets: ["T-UI1", "T-UI2"],
                to: { kind: "type", id: "bug" },
                title: "Set type to Bug?",
                label: "Set type",
              })
              .then(reported)
          }
        >
          Change type
        </button>
        <TicketMoveReview controller={controller} />
      </>
    );
  }
  const user = userEvent.setup();
  render(
    <TestReads>
      <Move />
    </TestReads>,
  );
  await user.click(screen.getByRole("button", { name: "Change type" }));
  const review = await screen.findByRole("dialog", {
    name: "Set type to Bug?",
  });
  expect(reported).not.toHaveBeenCalled();
  for (const note of [
    "Tess stops working on T-UI1.",
    "1 ticket keeps its status.",
    "Severity and Environment are no longer asked for. Values already there stay.",
    "Area is asked for now.",
  ])
    expect(within(review).getByText(note)).toBeTruthy();
  await user.click(
    within(review).getByRole("combobox", { name: "New status for Next" }),
  );
  await user.click(await screen.findByRole("option", { name: "Fixed" }));
  await user.click(within(review).getByRole("button", { name: "Set type" }));
  expect(invoke).toHaveBeenLastCalledWith("change_tickets", {
    requestId: expect.any(String),
    request: {
      tickets: ["T-UI1", "T-UI2"],
      to: { kind: "type", id: "bug" },
      basis: "tickets-before",
      moves: { "next-to-bugs": "fixed" },
    },
  });
  expect(reported).toHaveBeenCalledWith(applied);
});
