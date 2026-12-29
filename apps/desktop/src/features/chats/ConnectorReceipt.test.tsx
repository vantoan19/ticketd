// @vitest-environment jsdom
import { render, screen, within } from "@testing-library/react";
import { expect, test } from "vitest";
import type { ConnectorCallSummary } from "@/lib/api/connector-call";
import { ConnectorReceipt } from "./ConnectorReceipt";

test("shows the saved outcomes and opens only confirmed items at the service", () => {
  const changes: ConnectorCallSummary[] = [
    {
      connector: "notion",
      target: "Checkout retry fix",
      outcome: "made",
      link: "https://www.notion.so/checkout-retry-fix",
      why: null,
    },
    {
      connector: "linear",
      target: "Comment on TEST-7",
      outcome: "declined",
      link: null,
      why: null,
    },
    {
      connector: "linear",
      target: "Edit TEST-8",
      outcome: "blocked",
      link: null,
      why: "Blocked in Settings",
    },
    {
      connector: "linear",
      target: "Refund issue",
      outcome: "not_confirmed",
      link: null,
      why: "Linear stopped answering.",
    },
    {
      connector: "notion",
      target: "New page for support",
      outcome: "made",
      link: "javascript:void(0)",
      why: null,
    },
  ];
  const { container } = render(
    <ConnectorReceipt
      id="receipt"
      rows={changes.map((change, index) => ({
        id: String(index),
        change,
        ...(index === 0 && { tool: "notion-create-pages" }),
        ...(index === 4 && { tool: "unknown_tool" }),
      }))}
    />,
  );

  expect(screen.getByText("Outside ticketd")).toBeTruthy();
  expect(
    screen.getByText("2 changes made · 2 not made · 1 not confirmed"),
  ).toBeTruthy();
  expect(
    screen
      .getByRole("link", { name: "Open Checkout retry fix in Notion" })
      .getAttribute("href"),
  ).toBe("https://www.notion.so/checkout-retry-fix");
  expect(screen.getByText("New page in Notion")).toBeTruthy();
  const unknown = screen.getByText("New page for support").closest("li");
  expect(within(unknown!).getByText("Notion")).toBeTruthy();
  expect(screen.getByText("You declined it")).toBeTruthy();
  expect(screen.getByText("Blocked in Settings")).toBeTruthy();
  expect(screen.queryByText("Blocked")).toBeNull();
  const uncertain = screen.getByText("Refund issue").closest("li");
  expect(uncertain).not.toBeNull();
  expect(
    within(uncertain!).getByText("Linear stopped answering."),
  ).toBeTruthy();
  expect(container.querySelectorAll("a")).toHaveLength(1);
});
