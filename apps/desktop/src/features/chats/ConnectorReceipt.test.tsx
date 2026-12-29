// @vitest-environment jsdom
import { render, screen, within } from "@testing-library/react";
import { expect, test } from "vitest";
import type { ConnectorCallSummary } from "@/lib/api/connector-call";
import { ConnectorReceipt } from "./ConnectorReceipt";

test("shows the saved outcomes and opens only confirmed items at the service", () => {
  const changes: ConnectorCallSummary[] = [
    {
      connector: "linear",
      target: "Checkout retry fix",
      outcome: "made",
      link: "https://linear.app/workspace/issue/TEST-12",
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
      why: null,
    },
    {
      connector: "linear",
      target: "Refund issue",
      outcome: "not_confirmed",
      link: null,
      why: "Linear stopped answering.",
    },
  ];
  const { container } = render(
    <ConnectorReceipt
      id="receipt"
      rows={changes.map((change, index) => ({ id: String(index), change }))}
    />,
  );

  expect(screen.getByText("Outside ticketd")).toBeTruthy();
  expect(
    screen.getByText("1 change made · 2 not made · 1 not confirmed"),
  ).toBeTruthy();
  expect(
    screen
      .getByRole("link", { name: "Open Checkout retry fix in Linear" })
      .getAttribute("href"),
  ).toBe("https://linear.app/workspace/issue/TEST-12");
  expect(screen.getByText("You declined it")).toBeTruthy();
  expect(screen.getByText("Blocked")).toBeTruthy();
  const uncertain = screen.getByText("Refund issue").closest("li");
  expect(uncertain).not.toBeNull();
  expect(within(uncertain!).getByText("Not confirmed")).toBeTruthy();
  expect(
    within(uncertain!).getByText("Linear stopped answering."),
  ).toBeTruthy();
  expect(container.querySelectorAll("a")).toHaveLength(1);
});
