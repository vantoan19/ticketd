// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import type { Step, TicketdCall } from "./client";
import {
  ConnectorReceipt,
  type ConnectorReceiptEntry,
  UnconfirmedChanges,
} from "./ConnectorReceipt";
import { ConnectorNamesContext } from "./connector-names";
import { StepRow } from "./Transcript";

afterEach(cleanup);

type Receipt = NonNullable<TicketdCall["receipt"]>;

const services: Record<string, string> = { notion: "Notion", linear: "Linear" };

/** A saved change with the words the host gives it. */
function entry(
  summary: Pick<Receipt["summary"], "connector" | "target" | "outcome"> &
    Partial<Receipt["summary"]>,
  {
    verb = "change",
    tool,
    approved = null,
    allowedAt = null,
  }: {
    verb?: TicketdCall["verb"];
    tool?: string;
    approved?: Receipt["approved_input"];
    allowedAt?: string | null;
  } = {},
): ConnectorReceiptEntry & { call: TicketdCall } {
  const { connector, target } = summary;
  const receipt: Receipt = {
    summary: { link: null, why: null, ...summary },
    approved_input: approved,
    allowed_at: allowedAt,
  };
  return {
    id: `${connector}:${target}`,
    receipt,
    call: {
      verb,
      words: [
        ...(verb === "comment" ? [{ text: "on" }] : []),
        { text: target },
        { text: "in" },
        { text: services[connector] ?? connector },
      ],
      connector,
      ...(tool && { connector_tool: tool }),
      receipt,
    },
  };
}

function renderStep(
  call: TicketdCall,
  step: Pick<Step, "state"> & Partial<Step>,
) {
  return render(
    <StepRow
      harness="Codex"
      live={false}
      step={{ kind: "run", target: "Change", ticketd: [call], ...step }}
    />,
  );
}

test("a new page is named in the receipt and in its Step, and both open it", () => {
  const { call, ...row } = entry(
    {
      connector: "notion",
      target: "“Launch checklist”",
      outcome: "made",
      link: "https://www.notion.so/launch",
    },
    {
      verb: "create",
      tool: "notion-create-pages",
      allowedAt: new Date().toISOString(),
      approved: {
        place: "Private in Notion",
        before: null,
        exact: "Private input",
        preview: {
          kind: "page",
          title: "Launch checklist",
          markdown: "Page body",
        },
      },
    },
  );
  const receipt = render(
    <ConnectorReceipt id="receipt" rows={[{ ...row, call }]} />,
  );
  expect(screen.getByText("Launch checklist")).toBeTruthy();
  expect(screen.getByText("New page in Notion")).toBeTruthy();
  expect(screen.getByText("1 change made")).toBeTruthy();
  expect(
    screen
      .getByRole("link", { name: "Open Launch checklist in Notion" })
      .getAttribute("href"),
  ).toBe("https://www.notion.so/launch");
  expect(screen.queryByText(/Private input|Page body/)).toBeNull();
  receipt.unmount();

  renderStep(call, { state: "done" });
  fireEvent.click(
    screen.getByRole("button", {
      name: "Created “Launch checklist” in Notion",
    }),
  );
  expect(screen.getByText("Page body")).toBeTruthy();
  expect(screen.getByText(/^You allowed it (at|on) /)).toBeTruthy();
  expect(
    screen.getByRole("link", { name: "Open Launch checklist in Notion" }),
  ).toBeTruthy();
});

test("shows the saved outcomes and opens only confirmed items at the service", () => {
  const { container } = render(
    <ConnectorReceipt
      id="receipt"
      rows={[
        entry(
          {
            connector: "notion",
            target: "“Checkout retry fix”",
            outcome: "made",
            link: "https://www.notion.so/checkout-retry-fix",
          },
          { verb: "create", tool: "notion-create-pages" },
        ),
        entry(
          { connector: "linear", target: "TEST-7", outcome: "declined" },
          { verb: "comment", tool: "create_comment" },
        ),
        entry(
          {
            connector: "linear",
            target: "TEST-8",
            outcome: "blocked",
            why: "This tool is blocked in Settings → Plugins.",
          },
          { tool: "update_issue" },
        ),
        entry(
          {
            connector: "linear",
            target: "TEST-9",
            outcome: "not_made",
            why: "Linear is busy.",
          },
          { tool: "update_issue" },
        ),
        entry(
          {
            connector: "linear",
            target: "“Refund issue”",
            outcome: "not_confirmed",
            why: "Linear did not confirm this change within five minutes.",
          },
          { verb: "create", tool: "create_issue" },
        ),
        entry(
          {
            connector: "notion",
            target: "Support handoff",
            outcome: "made",
            link: "javascript:void(0)",
          },
          { tool: "unknown_tool" },
        ),
      ]}
    />,
  );

  expect(screen.getByText("Outside ticketd")).toBeTruthy();
  expect(
    screen.getByText("2 changes made · 3 not made · 1 not confirmed"),
  ).toBeTruthy();
  const rows = screen
    .getAllByRole("listitem")
    .map((row) =>
      [
        ...row.querySelectorAll(
          ".chat-connector-receipt-target > span, .chat-connector-receipt-outcome",
        ),
      ].map((part) => part.textContent),
    );
  expect(rows).toEqual([
    ["Checkout retry fix", "New page in Notion"],
    ["Comment on TEST-7", "Linear", "You declined it"],
    ["Change TEST-8", "Linear", "Blocked in Settings"],
    ["Change TEST-9", "Linear", "Linear is busy."],
    ["Create “Refund issue”", "Linear", "Not confirmed"],
    ["Changed Support handoff", "Notion"],
  ]);
  expect(container.querySelectorAll("a")).toHaveLength(1);
});

test("a plugin's change goes by the plugin's name, never by its id", () => {
  const row = entry(
    {
      connector: "plugin:harbor:crm",
      target: "Refund 12",
      outcome: "made",
    },
    { verb: "run", tool: "create_refund" },
  );
  const receipt = (names: ReadonlyMap<string, string>) => (
    <ConnectorNamesContext value={names}>
      <ConnectorReceipt id="receipt" rows={[row]} />
      <UnconfirmedChanges
        rows={[
          entry({
            connector: "plugin:harbor:crm",
            target: "Refund 13",
            outcome: "not_confirmed",
          }),
        ]}
      />
    </ConnectorNamesContext>
  );
  const view = render(receipt(new Map([["plugin:harbor:crm", "Harbor CRM"]])));
  expect(screen.getByText("Harbor CRM")).toBeTruthy();
  expect(screen.getByText("Did Harbor CRM make the change?")).toBeTruthy();
  expect(screen.getByText(/Check there before you ask again/)).toBeTruthy();

  view.rerender(receipt(new Map()));
  expect(screen.getByText("A plugin")).toBeTruthy();
  expect(screen.getByText("Did a plugin make the change?")).toBeTruthy();
  expect(view.container.textContent).not.toContain("plugin:");
});

test("a change nobody confirmed asks the person to check it at the service", () => {
  const rows = [
    entry(
      {
        connector: "notion",
        target: "“Launch checklist”",
        outcome: "not_confirmed",
        why: "Notion did not confirm this change within five minutes.",
      },
      {
        tool: "notion-update-page",
        approved: {
          place: "Notion page https://www.notion.so/launch",
          before: null,
          exact: "{}",
        },
      },
    ),
    entry(
      {
        connector: "linear",
        target: "“Refund issue”",
        outcome: "not_confirmed",
        why: "The service did not confirm this change within five minutes.",
      },
      { verb: "create", tool: "create_issue" },
    ),
    entry(
      {
        connector: "atlassian",
        target: "“Refund issue”",
        outcome: "not_confirmed",
        why: "The connection closed.",
      },
      { verb: "create", tool: "createJiraIssue" },
    ),
  ];
  render(
    <>
      <UnconfirmedChanges rows={rows} />
      <ConnectorReceipt id="receipt" rows={rows} />
    </>,
  );
  const [page, issue, jira] = screen.getAllByRole("status");
  expect(within(page!).getByText("Did Notion change the page?")).toBeTruthy();
  expect(
    within(page!).getByText(
      "Notion stopped answering. ticketd won’t send it again by itself.",
    ),
  ).toBeTruthy();
  expect(
    within(page!)
      .getByRole("link", { name: "Check in Notion" })
      .getAttribute("href"),
  ).toBe("https://www.notion.so/launch");

  // Without its own address, the service is the place to look.
  expect(within(issue!).getByText("Did Linear create the issue?")).toBeTruthy();
  expect(
    within(issue!).getByText(
      "Linear stopped answering. ticketd won’t send it again by itself.",
    ),
  ).toBeTruthy();
  expect(
    within(issue!)
      .getByRole("link", { name: "Check in Linear" })
      .getAttribute("href"),
  ).toBe("https://linear.app");

  // Atlassian has no one page for its services, so the words say where to look.
  expect(
    within(jira!).getByText(
      "Jira didn’t confirm this change. ticketd won’t send it again by itself. Look for “Refund issue” in Jira.",
    ),
  ).toBeTruthy();
  expect(within(jira!).queryByRole("link")).toBeNull();
  // The notes already say all a receipt could.
  expect(screen.queryByRole("region", { name: "Outside ticketd" })).toBeNull();
});

test("a declined Step keeps what was asked, and a block in Settings has nothing more to open", () => {
  const { call: declined } = entry(
    { connector: "linear", target: "TEST-7", outcome: "declined" },
    {
      verb: "comment",
      tool: "create_comment",
      approved: {
        place: "TEST-7",
        before: null,
        exact: "{}",
        preview: { kind: "comment", markdown: "Ready for review" },
      },
    },
  );
  const step = renderStep(declined, { state: "failed" });
  fireEvent.click(
    screen.getByRole("button", {
      name: "Comment on TEST-7 in Linear, Declined",
    }),
  );
  expect(screen.getByText("You declined it.")).toBeTruthy();
  expect(screen.getByText("Ready for review")).toBeTruthy();
  expect(screen.queryByText(/allowed/i)).toBeNull();
  step.unmount();

  const { call: blocked } = entry({
    connector: "linear",
    target: "TEST-8",
    outcome: "blocked",
    why: "This tool is blocked in Settings → Plugins.",
  });
  const { container } = renderStep(blocked, { state: "blocked" });
  expect(container.textContent).toContain("Blocked");
  expect(screen.queryByRole("button")).toBeNull();
});

test("a Step over the service's limit says why and when to try again", () => {
  renderStep(
    {
      verb: "read",
      words: [{ text: "MOR-128" }, { text: "in" }, { text: "Linear" }],
      connector: "linear",
      limit: { retry_at: new Date().toISOString() },
    },
    { state: "failed", result: "Linear allows 2,500 requests an hour." },
  );
  fireEvent.click(
    screen.getByRole("button", {
      name: "Read MOR-128 in Linear, Limit reached",
    }),
  );
  expect(
    screen.getByText("Linear allows 2,500 requests an hour."),
  ).toBeTruthy();
  expect(screen.getByText("Try again")).toBeTruthy();
  expect(screen.getByText(/^(At|On) /)).toBeTruthy();
});
