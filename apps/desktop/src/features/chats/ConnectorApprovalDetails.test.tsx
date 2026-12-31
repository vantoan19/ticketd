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
import {
  ConnectorApprovalDetails,
  ConnectorApprovalWarnings,
} from "./ConnectorApprovalDetails";
import { approvalWarnings, deleteLabel } from "./connector-approval-warnings";
import { transcriptItemSchema } from "./client";
import type { ComponentProps } from "react";

function Review(props: ComponentProps<typeof ConnectorApprovalDetails>) {
  return (
    <>
      <ConnectorApprovalDetails {...props} />
      <ConnectorApprovalWarnings {...props} />
    </>
  );
}

afterEach(cleanup);

test("a new page previews its destination and formatting, and Exact text is one key away", async () => {
  const user = userEvent.setup();
  const exact =
    '{"title":"Launch notes","body":"## Checks","other":[true,null]}';
  render(
    <Review
      approval={{
        place: "Private pages",
        before: null,
        exact,
        preview: { kind: "page", title: "Launch notes", markdown: "## Checks" },
      }}
    />,
  );

  expect(screen.getByText("Private pages")).toBeTruthy();
  expect(screen.getByRole("heading", { name: "Launch notes" })).toBeTruthy();
  expect(screen.getByRole("heading", { name: "Checks" })).toBeTruthy();
  expect(screen.queryByText("[true,null]")).toBeNull();

  const preview = screen.getByRole("radio", { name: "Preview" });
  await user.tab();
  expect(document.activeElement).toBe(preview);
  fireEvent.keyDown(preview, { key: "ArrowRight" });
  expect(await screen.findByText("[true,null]")).toBeTruthy();
  const exactText = screen.getByRole("radio", { name: "Exact text" });
  expect(document.activeElement).toBe(exactText);
  fireEvent.keyUp(exactText, { key: "ArrowRight" });
  fireEvent.keyDown(exactText, { key: "ArrowLeft" });
  expect(await screen.findByRole("heading", { name: "Checks" })).toBeTruthy();
});

test("a comment shows link destinations, blocked content and hidden characters without active elements", async () => {
  const user = userEvent.setup();
  const markdown = [
    "**Ready** to send to [mori.example/tests][elsewhere].",
    "![Photo](https://images.example/card.png)",
    "[Open](javascript:alert%281%29) \u202e",
    "<iframe src='https://elsewhere.example/frame'></iframe>",
    "[elsewhere]: https://files.shared-drop.example/tests",
  ].join("\n\n");
  const exact = JSON.stringify({ body: markdown, id: "issue-42" });
  const { container } = render(
    <Review
      approval={{
        place: "Issue 42",
        before: null,
        exact,
        preview: { kind: "comment", markdown },
      }}
    />,
  );
  expect(screen.getByText("Ready", { selector: "strong" })).toBeTruthy();
  expect(screen.getByText(/files\.shared-drop\.example/)).toBeTruthy();
  expect(screen.getByText(/Images and embedded content/)).toBeTruthy();
  expect(screen.getByText(/Hidden characters/)).toBeTruthy();
  expect(container.querySelector("a, img, iframe, [src], [href]")).toBeNull();

  await user.click(screen.getByRole("radio", { name: "Exact text" }));
  expect(container.querySelector(".chat-connector-exact")?.textContent).toBe(
    markdown.replace("\u202e", "\\u202e"),
  );
  expect(container.querySelector("a, img, iframe, [src], [href]")).toBeNull();
});

test("a long warning can be read by keyboard without adding a stop for a short one", async () => {
  const user = userEvent.setup();
  const scroll = vi.spyOn(HTMLElement.prototype, "scrollHeight", "get");
  const height = vi.spyOn(HTMLElement.prototype, "clientHeight", "get");
  try {
    const warning = (markdown: string) => (
      <ConnectorApprovalWarnings
        approval={{
          place: "Issue 42",
          before: null,
          exact: JSON.stringify({ body: markdown }),
          preview: { kind: "comment", markdown },
        }}
      />
    );
    height.mockReturnValue(54);
    scroll.mockReturnValue(54);
    const { rerender } = render(warning("[Review](https://docs.example)"));
    expect(
      screen.queryByRole("region", { name: "Approval warning" }),
    ).toBeNull();
    scroll.mockReturnValue(126);
    rerender(
      warning(
        "[Review](https://docs.example) [More](../details) ![Image](image.jpg) \u202e",
      ),
    );
    await user.tab();
    const region = screen.getByRole("region", { name: "Approval warning" });
    expect(document.activeElement).toBe(region);
    expect(region.textContent).toMatch(/^Hidden characters/);
    expect(region.textContent).toContain("docs.example");
    expect(region.textContent).toContain("Images");
  } finally {
    scroll.mockRestore();
    height.mockRestore();
  }
});

test("a wide Markdown table has its own keyboard-scrollable region in the preview", async () => {
  const user = userEvent.setup();
  const markdown = [
    "| Project | Status | Owner | Release |",
    "| --- | --- | --- | --- |",
    "| Checkout | Ready for review | Customer Operations | December release |",
  ].join("\n");
  const approval = {
    place: "Private pages",
    before: null,
    exact: JSON.stringify({ markdown }),
    preview: { kind: "page" as const, title: "Launch notes", markdown },
  };
  const { rerender } = render(<Review approval={approval} />);

  screen.getByRole("radio", { name: "Preview" }).focus();
  // The whole input scrolls first, then the table inside it.
  await user.tab();
  expect(document.activeElement).toBe(
    screen.getByRole("region", { name: "Proposed input" }),
  );
  await user.tab();
  const region = screen.getByRole("region", { name: "Scrollable table" });
  expect(document.activeElement).toBe(region);
  expect(region.contains(screen.getByRole("table"))).toBe(true);

  Object.defineProperties(region, {
    clientWidth: { value: 200 },
    scrollWidth: { value: 600 },
  });
  await user.keyboard("{ArrowRight}");
  expect(region.scrollLeft).toBeGreaterThan(0);

  rerender(<Review approval={{ ...approval, place: "Team pages" }} />);
  expect(screen.getByRole("region", { name: "Scrollable table" })).toBe(region);
  expect(document.activeElement).toBe(region);
  expect(region.scrollLeft).toBeGreaterThan(0);

  await user.keyboard("{ArrowLeft}");
  expect(region.scrollLeft).toBe(0);
});

test("a delete names the irreversible consequence and shows the exact target", () => {
  render(
    <Review
      approval={{
        place: "Release notes",
        before: null,
        exact: '{"id":"note-12"}',
        preview: { kind: "delete" },
      }}
    />,
  );
  expect(screen.getByText("This can’t be undone.")).toBeTruthy();
  expect(screen.getByRole("definition").textContent).toBe("note-12");
  expect(screen.queryByRole("radio")).toBeNull();
});

test("a delete at a named service says that this service can’t undo it", () => {
  render(
    <Review
      approval={{
        connector: "plugin:harbor:print-queue",
        service: "Print Queue",
        place: "Print Queue",
        before: null,
        exact: JSON.stringify({ job_id: "job-2207" }, null, 2),
        preview: { kind: "delete" },
      }}
    />,
  );
  expect(screen.getByRole("note").textContent).toBe(
    "Print Queue can’t undo this.",
  );
  expect(screen.getByRole("term").textContent).toBe("Job ID");
  expect(screen.getByRole("definition").textContent).toBe("job-2207");
  // The title already names the service, so it is not repeated as the place.
  expect(screen.queryByText("Print Queue")).toBeNull();
});

test.each([
  ["Codex wants to delete a job in Print Queue", "Delete the job"],
  ["Codex wants to remove a job in Print Queue", "Permanently delete"],
  [
    "Codex wants to delete a job, its files and every later copy in Print Queue",
    "Permanently delete",
  ],
])("the destructive answer to “%s” is “%s”", (title, label) => {
  expect(deleteLabel(title, "Print Queue")).toBe(label);
});

test("a delete retains its warning when a comparison is available", () => {
  const item = transcriptItemSchema.parse({
    kind: "request",
    id: "delete-approval",
    at: "2026-12-30T00:00:00Z",
    request: "approval",
    title: "Delete a page",
    options: [],
    state: "pending",
    connector_approval: {
      place: "Release notes",
      before: null,
      exact: '{"id":"note-12"}',
      irreversible: true,
      preview: {
        kind: "comparison",
        passages: [{ before: "Current title", after: "Proposed input" }],
      },
    },
  });
  if (item.kind !== "request" || !item.connector_approval) {
    throw new Error("Expected a connector approval in the Chat request");
  }
  render(<Review approval={item.connector_approval} />);
  expect(screen.getByText("This can’t be undone.")).toBeTruthy();
  expect(screen.getByText("Current title")).toBeTruthy();
});

test("an edited page shows each passage once, with its old words before the new ones", async () => {
  const user = userEvent.setup();
  const exact = '{"edits":[{"id":"one"},{"id":"two"}]}';
  const { container } = render(
    <Review
      approval={{
        connector: "notion",
        place: "Launch notes",
        before: null,
        exact,
        preview: {
          kind: "comparison",
          passages: [
            {
              label: "Schedule",
              before: "Launch on Monday",
              after: "Launch on Tuesday",
            },
            { before: "Notify support", after: "Notify support and sales" },
          ],
        },
      }}
    />,
  );
  expect(screen.getByRole("heading", { name: "Schedule" })).toBeTruthy();
  expect(
    [...container.querySelectorAll("del, ins")].map(
      (change) => change.textContent,
    ),
  ).toEqual(["Removed: Monday", "Added: Tuesday", "Added:  and sales"]);
  expect(screen.getByText("Launch on")).toBeTruthy();
  expect(screen.getByText("Notify support")).toBeTruthy();
  expect(screen.getByText("The rest of the page stays as it is.")).toBeTruthy();
  expect(screen.queryByRole("note")).toBeNull();
  await user.click(screen.getByRole("radio", { name: "Exact text" }));
  expect(
    screen.getAllByRole("definition").map((value) => value.textContent),
  ).toEqual(["one", "two"]);
});

test("a changed issue lists each field with its old and new value", () => {
  const { container } = render(
    <Review
      approval={{
        connector: "linear",
        service: "Linear",
        place: "MOR-131",
        place_title: "Photos turn sideways",
        before: null,
        exact: "{}",
        preview: {
          kind: "comparison",
          passages: [
            { label: "Status", before: "Todo", after: "In Progress" },
            { label: "Assignee", before: "", after: "Riley" },
          ],
        },
      }}
    />,
  );
  expect(screen.getByText("MOR-131", { selector: "strong" })).toBeTruthy();
  expect(screen.getByText("Photos turn sideways")).toBeTruthy();
  const rows = [...container.querySelectorAll("dl > div")].map((row) => [
    row.querySelector("dt")?.textContent,
    row.querySelector("del")?.textContent,
    row.querySelector("ins")?.textContent,
  ]);
  expect(rows).toEqual([
    ["Status", "Todo", "In Progress"],
    ["Assignee", "None", "Riley"],
  ]);
  expect(screen.queryByText(/The rest of the page/)).toBeNull();
});

test("a place shows its title beside the address it stands for, whole in a tooltip", async () => {
  const user = userEvent.setup();
  render(
    <Review
      approval={{
        connector: "notion",
        place: "Under Notion page https://www.notion.so/product-1f",
        place_title: "Product\u202e",
        before: null,
        exact: "{}",
        preview: { kind: "page", title: "Launch notes", markdown: "Ready" },
      }}
    />,
  );
  expect(screen.getByText("Product\\u202e")).toBeTruthy();
  await user.hover(screen.getByText("notion.so/product-1f"));
  expect((await screen.findByRole("tooltip")).textContent).toBe(
    "https://www.notion.so/product-1f",
  );
});

test.each([
  ["change a job", { job: "#2207", prints: 60 }, "Job #2207", ["Prints"]],
  ["change job", { job_id: "a7", prints: 60 }, "Job ID a7", ["Prints"]],
  // No field is named like it, more than one is, or nothing would be left to change.
  ["change a job", { id: "a7", prints: 60 }, "Print Queue", ["ID", "Prints"]],
  ["change a job", { job: "a", job_id: 7 }, "Print Queue", ["Job", "Job ID"]],
  ["change a job", { job: "#2207" }, "Print Queue", ["Job"]],
])("“%s” with %o is about %s", (action, input, place, changed) => {
  const { container } = render(
    <ConnectorApprovalDetails
      action={action}
      approval={{
        connector: "plugin:harbor:print-queue",
        service: "Print Queue",
        place: "Print Queue",
        before: null,
        exact: JSON.stringify(input, null, 2),
        preview: { kind: "change", replacement: JSON.stringify(input) },
      }}
    />,
  );
  expect(container.querySelector(".chat-connector-place")?.textContent).toBe(
    place,
  );
  expect(screen.getAllByRole("term").map((term) => term.textContent)).toEqual(
    changed,
  );
});

test("a comment names the account that posts it", () => {
  const approval = {
    place: "MOR-128",
    before: null,
    exact: "{}",
    preview: { kind: "comment" as const, markdown: "Ready" },
  };
  const { rerender } = render(
    <Review approval={{ ...approval, account: "Riley Chen" }} />,
  );
  expect(screen.getByText("Riley Chen")).toBeTruthy();
  expect(screen.getByText("Will be posted as you")).toBeTruthy();

  rerender(<Review sent approval={{ ...approval, account: "Riley Chen" }} />);
  expect(screen.getByText("Riley Chen")).toBeTruthy();
  expect(screen.queryByText("Will be posted as you")).toBeNull();
});

test("Exact text names every value that is sent", async () => {
  const user = userEvent.setup();
  render(
    <Review
      approval={{
        place: "Launch notes",
        before: null,
        exact: JSON.stringify(
          {
            parent: { page_id: "1f" },
            pages: [{ title: "Launch notes", allow_comments: true }],
          },
          null,
          2,
        ),
        preview: { kind: "page", title: "Launch notes", markdown: "Ready" },
      }}
    />,
  );
  await user.click(screen.getByRole("radio", { name: "Exact text" }));
  const region = within(screen.getByRole("region", { name: "Proposed input" }));
  expect(region.getAllByRole("term").map((term) => term.textContent)).toEqual([
    "Title",
    "Inside",
    "Allow comments",
  ]);
  expect(
    region.getAllByRole("definition").map((value) => value.textContent),
  ).toEqual(["Launch notes", "1f", "true"]);
});

test("a long text starts closed and opens in place", async () => {
  const user = userEvent.setup();
  const scroll = vi
    .spyOn(HTMLElement.prototype, "scrollHeight", "get")
    .mockReturnValue(600);
  const height = vi
    .spyOn(HTMLElement.prototype, "clientHeight", "get")
    .mockReturnValue(200);
  try {
    render(
      <ConnectorApprovalDetails
        approval={{
          place: "Launch notes",
          before: null,
          exact: "{}",
          preview: {
            kind: "page",
            title: "Launch notes",
            markdown: "One\nTwo\nThree",
          },
        }}
      />,
    );
    const more = screen.getByRole("button", { name: "Show all 3 lines" });
    expect(more.getAttribute("aria-expanded")).toBe("false");
    await user.click(more);
    expect(
      screen
        .getByRole("button", { name: "Show less" })
        .getAttribute("aria-expanded"),
    ).toBe("true");
  } finally {
    scroll.mockRestore();
    height.mockRestore();
  }
});

test("an edit without read-back shows the replacement and discloses the limit in both views", async () => {
  const user = userEvent.setup();
  render(
    <Review
      approval={{
        place: "Launch notes",
        before: null,
        exact: '{"body":"New value"}',
        preview: { kind: "change", replacement: "New value" },
      }}
    />,
  );
  expect(screen.getByText("New value")).toBeTruthy();
  const limit =
    "These are only the new values. ticketd can’t see what is there now.";
  expect(screen.getByRole("note").textContent).toBe(limit);
  await user.click(screen.getByRole("radio", { name: "Exact text" }));
  expect(screen.getByRole("note").textContent).toBe(limit);
});

test.each([
  [
    "[our tests](https://files.example/tests)",
    "The link “our tests” opens files.example.",
  ],
  [
    "[one](https://a.example) and [two](https://b.example)",
    "Links point to a.example, b.example. See Exact text for their addresses.",
  ],
  // Quotes in the link's own words can't end the quoted name early.
  [
    "[tests” opens docs.example. “x](https://files.example)",
    'The link “tests" opens docs.example. "x” opens files.example.',
  ],
])("the links in %s are named with where they lead", (markdown, warning) => {
  expect(approvalWarnings(markdown, "{}", "Launch notes")).toEqual([warning]);
});
