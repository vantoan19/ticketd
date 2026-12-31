// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import {
  ConnectorApprovalDetails,
  ConnectorApprovalWarnings,
} from "./ConnectorApprovalDetails";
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
  expect(screen.queryByText(exact)).toBeNull();

  const preview = screen.getByRole("radio", { name: "Preview" });
  await user.tab();
  expect(document.activeElement).toBe(preview);
  fireEvent.keyDown(preview, { key: "ArrowRight" });
  expect(await screen.findByText(exact)).toBeTruthy();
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
  expect(container.querySelector("pre")?.textContent).toBe(
    exact.replace("\u202e", "\\u202e"),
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
  expect(screen.getByText("This delete can’t be undone.")).toBeTruthy();
  expect(screen.getByText('{"id":"note-12"}')).toBeTruthy();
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
  expect(screen.getByText("This delete can’t be undone.")).toBeTruthy();
  expect(screen.getByText("Current title")).toBeTruthy();
});

test("an edit lists each old passage and its replacement independently of Exact text", async () => {
  const user = userEvent.setup();
  const exact = '{"edits":[{"id":"one"},{"id":"two"}]}';
  render(
    <Review
      approval={{
        place: "Launch notes",
        before: null,
        exact,
        preview: {
          kind: "comparison",
          passages: [
            { before: "Launch on Monday", after: "Launch on Tuesday" },
            { before: "Notify support", after: "Notify support and sales" },
          ],
        },
      }}
    />,
  );
  const changes = screen.getAllByRole("listitem");
  expect(
    changes.map((change) => change.querySelector("del")?.textContent),
  ).toEqual(["Launch on Monday", "Notify support"]);
  expect(
    changes.map((change) => change.querySelector("ins")?.textContent),
  ).toEqual(["Launch on Tuesday", "Notify support and sales"]);
  expect(screen.queryByText(/current values/)).toBeNull();
  await user.click(screen.getByRole("radio", { name: "Exact text" }));
  expect(screen.getByText(exact)).toBeTruthy();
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
  expect(screen.getByRole("note").textContent).toMatch(
    /can’t read the current values/,
  );
  await user.click(screen.getByRole("radio", { name: "Exact text" }));
  expect(screen.getByRole("note").textContent).toMatch(
    /can’t read the current values/,
  );
});
