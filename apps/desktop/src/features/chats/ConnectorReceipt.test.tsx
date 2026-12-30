// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import type { ConnectorCallSummary } from "@/lib/api/connector-call";
import {
  ConnectorReceipt,
  type ConnectorReceiptEntry,
} from "./ConnectorReceipt";
import { StepRow } from "./Transcript";

afterEach(cleanup);

function renderNotionPageStep(row: ConnectorReceiptEntry) {
  return render(
    <StepRow
      harness="Codex"
      live={false}
      step={{
        kind: "run",
        state: "done",
        target: row.change.target,
        ticketd: [
          {
            verb: "change",
            words: [
              { text: row.change.target },
              { text: "in" },
              { text: "Notion" },
            ],
            connector: "notion",
            connector_tool: row.tool,
            receipt: {
              summary: row.change,
              approved_input: row.approvedInput ?? null,
              allowed_at: null,
            },
          },
        ],
      }}
    />,
  );
}

test("private Notion pages share a destination but each Open link names its approved page", () => {
  const pages = ["Launch checklist", "Support handoff"];
  const rows = pages.map((title, index): ConnectorReceiptEntry => ({
    id: String(index),
    tool: "notion-create-pages",
    change: {
      connector: "notion",
      target: "Private in Notion",
      outcome: "made",
      link: `https://www.notion.so/page-${index}`,
      why: null,
    },
    approvedInput: {
      place: "Private in Notion",
      before: null,
      exact: "Private input",
      preview: { kind: "page", title, markdown: "Page body" },
    },
  }));
  render(<ConnectorReceipt id="receipt" rows={rows} />);

  for (const [index, title] of pages.entries()) {
    const row = within(screen.getByText(title).closest("li")!);
    expect(row.getByText("New page · Private in Notion")).toBeTruthy();
    expect(
      row
        .getByRole("link", { name: `Open ${title} in Notion` })
        .getAttribute("href"),
    ).toBe(`https://www.notion.so/page-${index}`);
  }
  expect(screen.queryByText(/Private input|Page body/)).toBeNull();

  for (const [index, row] of rows.entries()) {
    const step = renderNotionPageStep(row);
    const title = pages[index];
    const button = screen.getByRole("button", {
      name: `Created ${title} in Notion`,
    });
    expect(button.textContent).toBe(`Created ${title} in Notion`);
    fireEvent.click(button);
    expect(
      within(step.container).getByRole("link", {
        name: `Open ${title} in Notion`,
      }),
    ).toBeTruthy();
  }
});

test("an older Notion Step without a reviewed title names its destination once", () => {
  renderNotionPageStep({
    id: "legacy",
    tool: "notion-create-pages",
    change: {
      connector: "notion",
      target: "Private in Notion",
      outcome: "made",
      link: null,
      why: null,
    },
  });
  expect(screen.getByRole("button").textContent).toBe(
    "Created a page · Private in Notion",
  );
});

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
