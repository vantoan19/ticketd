// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import {
  DocumentNavigation,
  PlanNavigation,
  WhiteboardNavigation,
} from "@/features/documents/navigation";
import { TicketNavigation } from "@/features/tickets/navigation";
import { TestReads } from "@/lib/workspace-reads/testing";
import { MarkdownDocument } from "./MarkdownDocument";

vi.mock("mermaid", () => ({
  default: {
    initialize: vi.fn(),
    render: vi.fn(async () => ({ svg: "<svg><text>Diagram</text></svg>" })),
  },
}));
Object.defineProperty(window, "matchMedia", {
  configurable: true,
  value: () => ({
    matches: false,
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
  }),
});
const bridge = vi.hoisted(() => ({
  invoke: vi.fn(),
  convertFileSrc: (path: string, protocol: string) => `${protocol}://${path}`,
}));
vi.mock("@tauri-apps/api/core", () => bridge);
afterEach(cleanup);

test("renders GFM while keeping executable links and raw HTML inert", () => {
  const { container } = render(
    <MarkdownDocument
      source={
        "# Plan\n\n- [x] Ready\n\n| Key | Value |\n| --- | --- |\n| Name | ticketd |\n\n[Docs](https://example.com) [Unsafe](javascript:alert%281%29)\n\n<script>alert(1)</script><img src=x onerror=alert(1)>"
      }
    />,
  );
  expect(screen.getByRole("heading", { name: "Plan" })).toBeTruthy();
  expect(screen.getByRole("img", { name: "Done" })).toBeTruthy();
  expect(screen.getByRole("table")).toBeTruthy();
  expect(screen.getByRole("link", { name: "Docs" }).getAttribute("href")).toBe(
    "https://example.com",
  );
  expect(screen.queryByRole("link", { name: "Unsafe" })).toBeNull();
  expect(container.querySelector("script, img")).toBeNull();
});

test("labels code blocks and copies their source without changing document content", async () => {
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText },
  });
  render(
    <MarkdownDocument source={'```typescript\nconst title = "Ticket";\n```'} />,
  );
  expect(screen.getByText("TypeScript")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Copy code" }));
  await waitFor(() =>
    expect(writeText).toHaveBeenCalledWith('const title = "Ticket";\n'),
  );
  // The icon button confirms with a check mark instead of a status line.
  await waitFor(() =>
    expect(
      screen.getByRole("button", { name: "Copy code" }).querySelector("svg"),
    ).toBeTruthy(),
  );
});

test("routes multiple Mermaid fences to diagrams and copies the exact original CRLF source", async () => {
  const { container } = render(
    <MarkdownDocument
      source={
        '```mermaid\r\ngraph LR\r\n  A["Xin chào 🌿"] --> B\r\n```\r\n\r\n```mermaid\ngraph LR; C-->D\n```'
      }
    />,
  );
  const toggles = screen.getAllByRole("button", { name: "Source" });
  expect(toggles).toHaveLength(2);
  fireEvent.click(toggles[0]!);
  expect(
    container.querySelector('[aria-label="Mermaid source"]')?.textContent,
  ).toBe('graph LR\r\n  A["Xin chào 🌿"] --> B\r\n');
});

test("highlights known code languages while preserving literal HTML as code", async () => {
  const code = 'const label = "<img src=x onerror=alert(1)>";';
  const { container } = render(
    <MarkdownDocument source={"```typescript\n" + code + "\n```"} />,
  );
  expect(container.querySelector("pre code")?.textContent).toBe(code + "\n");
  // The highlighter loads with the first code block.
  await waitFor(() =>
    expect(container.querySelector("pre code span")?.textContent).toBe("const"),
  );
  expect(container.querySelector("pre code")?.textContent).toBe(code + "\n");
  expect(container.querySelector("img")).toBeNull();
});

test("opens a Document link from Markdown", () => {
  const open = vi.fn();
  render(
    <DocumentNavigation.Provider value={open}>
      <MarkdownDocument source="[Context](ticketd://document/doc-1)" />
    </DocumentNavigation.Provider>,
  );
  fireEvent.click(screen.getByRole("button", { name: "Context" }));
  expect(open).toHaveBeenCalledWith("doc-1");
});

test("opens a Plan link from Markdown", () => {
  const open = vi.fn();
  render(
    <PlanNavigation.Provider value={open}>
      <MarkdownDocument source="[Plan](ticketd://plan/plan-1)" />
    </PlanNavigation.Provider>,
  );
  fireEvent.click(screen.getByRole("button", { name: "Plan" }));
  expect(open).toHaveBeenCalledWith("plan-1");
});

test("marks a linked Document that is in the Trash", async () => {
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "show_document")
      return {
        id: "doc",
        title: "Old",
        body: "",
        created_at: "2026-01-01T00:00:00Z",
        updated_at: "2026-01-01T00:00:00Z",
        trashed: true,
      };
    throw new Error(`Unexpected ${command}`);
  });
  render(
    <DocumentNavigation.Provider value={vi.fn()}>
      <MarkdownDocument source="See [Old](ticketd://document/doc)" />
    </DocumentNavigation.Provider>,
  );
  expect(
    await screen.findByRole("button", { name: "Old (Trash)" }),
  ).toBeTruthy();
});

test("shows a typed <tag> as literal text instead of dropping it", () => {
  const { container } = render(
    <MarkdownDocument source={"Use the <config> value\n\n<div>block</div>"} />,
  );
  expect(container.textContent).toContain("Use the <config> value");
  expect(container.textContent).toContain("<div>block</div>");
  expect(container.querySelector("config, .markdown-document div")).toBeNull();
});

test("draws an attachment image in the text and opens its preview (MK-02)", async () => {
  const file = {
    id: "file-1",
    display_name: "Board icon",
    original_filename: "board.png",
    size_bytes: 2048,
    kind: "local_snapshot",
    locator: "board.png",
  };
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "resolve_attachment_uri") return file;
    if (command === "attachment_workspace_id") return "workspace-1";
    if (command === "attachment_availability")
      return [{ id: file.id, state: "downloaded", progress: null }];
    if (command === "attachment_preview")
      return {
        attachment: file,
        status: "available",
        media_type: "image/png",
        message: null,
        can_open: true,
        usage: { total: 1, legacy_drafts_pending: false, entries: [] },
      };
    return null;
  });
  render(
    <TestReads>
      <MarkdownDocument source="![Board icon](ticketd://attachment/workspace-1/file-1)" />
    </TestReads>,
  );
  const image = await screen.findByRole("img", { name: "Board icon" });
  expect(image.getAttribute("src")).toContain("file-1");
  expect(screen.getByRole("button", { name: "Open Board icon" })).toBeTruthy();
});

test("keeps a file that is not a picture as its label (MK-02)", async () => {
  bridge.invoke.mockImplementation(async (command: string) =>
    command === "resolve_attachment_uri"
      ? {
          id: "file-2",
          display_name: "Notes",
          original_filename: "notes.pdf",
          size_bytes: 2048,
          kind: "local_snapshot",
          locator: "notes.pdf",
        }
      : null,
  );
  render(
    <TestReads>
      <MarkdownDocument source="![Notes](ticketd://attachment/workspace-1/file-2)" />
    </TestReads>,
  );
  expect(await screen.findByRole("button", { name: "Notes" })).toBeTruthy();
  expect(screen.queryByRole("img", { name: "Notes" })).toBeNull();
});

test("renders both Markdown hard breaks as line breaks", () => {
  const { container } = render(
    <MarkdownDocument
      source={"Spaces break  \nhere.\n\nBackslash breaks\\\nthere."}
    />,
  );
  const paragraphs = container.querySelectorAll("p");
  expect(paragraphs).toHaveLength(2);
  for (const paragraph of paragraphs)
    expect(paragraph.querySelectorAll("br")).toHaveLength(1);
});

test("marks a paragraph that is only bold so a Chat can set it as a heading", () => {
  const { container } = render(
    <MarkdownDocument
      source={
        "**What the plan does:**\n\n- First\n\nA **bold** word inside prose.\n\n**Lead-in** followed by prose.\n\n**One** **two**\n\n**Alpha**__Beta__\n\n__Underscored__\n\n- **Item**\n\n- Second"
      }
    />,
  );
  const marked = [...container.querySelectorAll("p[data-bold-only]")].map(
    (paragraph) => paragraph.textContent,
  );
  expect(marked).toEqual(["What the plan does:", "AlphaBeta", "Underscored"]);
});

test("renders GitHub-style callouts and leaves regular blockquotes unchanged", () => {
  const { container } = render(
    <MarkdownDocument
      source={[
        "> [!NOTE]\n> Helpful context for readers.",
        "> [!TIP]\n> Try running fast checks first.",
        "> [!IMPORTANT]\n> Always run migrations before release.",
        "> [!WARNING]\n> Lock timeout may expire under load.",
        "> [!CAUTION]\n> Destructive action cannot be undone.",
        "> Plain regular blockquote.",
      ].join("\n\n")}
    />,
  );

  const callouts = [
    ...container.querySelectorAll<HTMLElement>("[data-callout]"),
  ];
  expect(callouts.map((el) => el.dataset.callout)).toEqual([
    "note",
    "tip",
    "important",
    "warning",
    "caution",
  ]);
  expect(
    callouts.map((el) => el.querySelector(".md-callout-head")?.textContent),
  ).toEqual(["Note", "Tip", "Important", "Warning", "Caution"]);
  expect(callouts[0]?.getAttribute("role")).toBe("note");
  expect(callouts[0]?.querySelector(".md-callout-body")?.textContent).toBe(
    "Helpful context for readers.",
  );
  expect(callouts[3]?.querySelector(".md-callout-body")?.textContent).toBe(
    "Lock timeout may expire under load.",
  );

  const plainQuotes = container.querySelectorAll("blockquote");
  expect(plainQuotes).toHaveLength(1);
  expect(plainQuotes[0]?.textContent?.trim()).toBe("Plain regular blockquote.");
});

test("wraps wide GFM tables in a locally scrollable region", () => {
  render(
    <MarkdownDocument
      source={
        "| Col A | Col B | Col C | Col D | Col E |\n| --- | --- | --- | --- | --- |\n| 1 | 2 | 3 | 4 | 5 |"
      }
    />,
  );
  const region = screen.getByRole("region", { name: "Table" });
  expect(region.className).toContain("markdown-table-scroll");
  expect(within(region).getByRole("table")).toBeTruthy();
});

test("renders visual and ticketd-visual fenced blocks via InlineVisualCard with Send to Chat and safe fallback", () => {
  const onSendToChat = vi.fn();
  const chartJson = JSON.stringify({
    title: "Suite Pass Rate",
    kpis: [{ label: "Passed", value: "218" }],
    bars: [{ label: "Desktop", value: 218, display: "218" }],
    prompt: "Summarize Desktop test results.",
  });
  const source = [
    "```visual",
    chartJson,
    "```",
    "",
    "```ticketd-visual",
    '<svg viewBox="0 0 80 24"><text x="4" y="16" font-size="12">99%</text></svg>',
    "```",
    "",
    "```visual",
    "{ bad json",
    "```",
  ].join("\n");

  const { container } = render(
    <MarkdownDocument source={source} onSendToChat={onSendToChat} />,
  );

  expect(screen.getByText("Suite Pass Rate")).toBeTruthy();
  const frame = container.querySelector("iframe");
  expect(frame?.getAttribute("sandbox")).toBe("");
  expect(frame?.getAttribute("referrerpolicy")).toBe("no-referrer");
  expect(screen.getByRole("alert").textContent).toContain("visual");

  const chartCard = screen.getByRole("region", { name: "Suite Pass Rate" });
  fireEvent.click(
    within(chartCard).getByRole("button", { name: "Send to Chat" }),
  );
  expect(onSendToChat).toHaveBeenCalledExactlyOnceWith(
    "Summarize Desktop test results.",
    "Suite Pass Rate",
  );
});

test("renders standalone ticketd://ticket/ links as WorkspaceEntityCard when entityCards is enabled while keeping prose links inline", () => {
  const select = vi.fn();
  const source = [
    "See [T-AB12](ticketd://ticket/T-AB12) for details.",
    "",
    "[Implement dark theme](ticketd://ticket/T-AB12)",
  ].join("\n");

  const { container } = render(
    <TestReads>
      <TicketNavigation.Provider value={select}>
        <MarkdownDocument source={source} select={select} entityCards />
      </TicketNavigation.Provider>
    </TestReads>,
  );

  const card = container.querySelector(".rich-entity-card");
  expect(card).not.toBeNull();
  expect(
    within(card as HTMLElement).getByText("Implement dark theme"),
  ).toBeTruthy();
  expect(within(card as HTMLElement).getByText("T-AB12")).toBeTruthy();

  const openBtn = screen.getByRole("button", { name: "Open T-AB12" });
  fireEvent.click(openBtn);
  expect(select).toHaveBeenCalledWith("T-AB12");

  const prose = container.querySelector("p");
  expect(prose).not.toBeNull();
  expect(prose?.textContent).toContain("See T-AB12 for details.");
  expect(prose?.querySelector(".rich-entity-card")).toBeNull();
});

test("groups 2+ consecutive media and PDF proofs into a 2-up .rich-media-grid when richMedia is enabled", () => {
  const source = [
    "![Before](before.png)",
    "",
    "[Audit Report](docs/audit.pdf)",
  ].join("\n");

  const { container } = render(<MarkdownDocument source={source} richMedia />);

  const grid = container.querySelector(".rich-media-group .rich-media-grid");
  expect(grid).not.toBeNull();
  expect(within(grid as HTMLElement).getByText("Before")).toBeTruthy();
  expect(within(grid as HTMLElement).getByText("PNG")).toBeTruthy();
  expect(within(grid as HTMLElement).getByText("Audit Report")).toBeTruthy();
  expect(within(grid as HTMLElement).getByText("PDF")).toBeTruthy();
});

test("opens a board or a note from its link", () => {
  const open = vi.fn();
  render(
    <WhiteboardNavigation.Provider value={open}>
      <MarkdownDocument source="[Scratchpad](ticketd://board/b1) and [a thought](ticketd://note/n1)" />
    </WhiteboardNavigation.Provider>,
  );
  fireEvent.click(screen.getByText("Scratchpad"));
  fireEvent.click(screen.getByText("a thought"));
  expect(open.mock.calls).toEqual([[{ board: "b1" }], [{ note: "n1" }]]);
});
