import { expect, test } from "vitest";
import type { TicketdCall } from "./client";
import { connectorAction, type TurnRow, type ViewStep } from "./model";
import { stretchWords } from "./stretch";

let made = 0;
function row(
  connector: string,
  state: ViewStep["state"],
  call: Partial<TicketdCall> = {},
): TurnRow {
  return {
    kind: "step",
    key: `step-${(made += 1)}`,
    step: {
      kind: "run",
      state,
      target: "MOR-128",
      ticketd: [
        {
          verb: "read",
          words: [{ text: "MOR-128" }, { text: "in" }, { text: connector }],
          connector,
          ...call,
        },
      ],
    },
  };
}

test("the line over closed Steps names one connector and counts several", () => {
  expect(stretchWords([row("notion", "done"), row("notion", "done")])).toBe(
    "Used Notion",
  );
  expect(stretchWords([row("notion", "done"), row("linear", "done")])).toBe(
    "Used 2 connectors",
  );
  const plugin = [row("plugin:harbor:crm", "done")];
  expect(stretchWords(plugin)).toBe("Used a plugin");
  expect(
    stretchWords(plugin, new Map([["plugin:harbor:crm", "Harbor CRM"]])),
  ).toBe("Used Harbor CRM");
});

test("it says what stopped a connector instead of counting a failure", () => {
  expect(
    stretchWords([
      row("notion", "failed", { recovery: "sign_in_again" }),
      row("notion", "failed", { recovery: "connect" }),
      row("notion", "failed", { limit: {} }),
      row("notion", "blocked"),
      row("notion", "unknown"),
      row("notion", "failed"),
    ]),
  ).toBe(
    "Used Notion · 1 not signed in · 1 not connected · 1 over the limit · 1 blocked · 1 not confirmed · 1 failed",
  );
});

test("a connector's action leaves out the service its row already names", () => {
  const call: TicketdCall = {
    verb: "comment",
    words: [
      { text: "on" },
      { text: "MOR-128" },
      { text: "in" },
      { text: "Linear" },
    ],
    connector: "linear",
  };
  expect(connectorAction(call)).toBe("Comment on MOR-128");
  expect(connectorAction(call, 1)).toBe("Commented on MOR-128");
});
