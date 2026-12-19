import { describe, expect, test } from "vitest";
import type { BrowseTicket, Ticket } from "@/lib/api/client";
import { compactFixture } from "@/test/ticket-row-fixtures";
import { ticketFor } from "./open-ticket/parts/ticket-fixture";
import {
  fittingTags,
  readiness,
  readinessLabel,
  readinessShortLabel,
} from "./ticket-row";

describe.each(["full Ticket", "compact row"])("%s", (shape) => {
  function blockedTicket(prerequisites: Ticket["prerequisites"]): BrowseTicket {
    const state = {
      status: "Todo",
      availability: "Blocked",
      source: null,
    } as const;
    const ticket = ticketFor("T-KQ1", { ...state, prerequisites });
    return shape === "full Ticket"
      ? ticket
      : { ...compactFixture(ticket), ...state };
  }

  test("a blocker in Trash is named as such", () => {
    const ticket = blockedTicket([
      {
        reference: "T-KQ7",
        title: "Blocker",
        status: "Todo",
        trashed: true,
        unresolved: true,
      },
    ]);
    expect(readinessLabel(readiness(ticket))).toBe(
      "Blocked by T-KQ7 (in Trash)",
    );
  });

  test("the visible label keeps the blocker count short", () => {
    const ticket = blockedTicket([
      {
        reference: "T-KQ8",
        title: "Completed prerequisite",
        status: "Done",
        trashed: false,
        unresolved: false,
      },
      ...["T-KQ2", "T-KQ3", "T-KQ4"].map((reference) => ({
        reference,
        title: "Blocker",
        status: "Todo",
        trashed: false,
        unresolved: true,
      })),
    ]);
    expect(readinessShortLabel(readiness(ticket))).toBe("Blocked by T-KQ2 +2");
    expect(readinessLabel(readiness(ticket))).toBe(
      "Blocked by T-KQ2 and 2 more",
    );
  });
});

test("line two shows every tag that fits and counts the rest", () => {
  // Two 60px pills and a 32px "+N" pill in a 192px half-line.
  expect(fittingTags([60, 60], 192, () => 24)).toBe(2);
  expect(fittingTags([60, 60, 60], 187, () => 24)).toBe(2);
  expect(fittingTags([60, 60, 60], 100, () => 24)).toBe(1);
  expect(fittingTags([60], 24, () => 24)).toBe(0);
});
