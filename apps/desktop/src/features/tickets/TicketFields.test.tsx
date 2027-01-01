// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import {
  client,
  type Project,
  type ProjectField,
  type Ticket,
} from "@/lib/api/client";
import { TestOpenTicket } from "./open-ticket/testing";
import { CardFields } from "./CardFields";
import { OnCards } from "./OnCards";
import { TestReads } from "@/lib/workspace-reads/testing";
import { TicketContextLine } from "./TicketContextLine";
import { TicketFieldValue } from "./TicketFieldValue";
import { historySentence } from "./history-sentence";
import type { LinkedWorkState } from "./useLinkedWork";
import { WorkspaceFieldColumns } from "./workspace-fields";

window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const def = (id: string, name: string, more: object = {}) => ({
  id,
  name,
  type: "text" as const,
  on_cards: false,
  types: [],
  options: [],
  ...more,
});
const fields = [
  def("h", "Headline", { on_cards: true }),
  def("w", "Words", { type: "number" }),
  def("c", "Cleared", { type: "checkbox", on_cards: true }),
  def("p", "Publish date", { type: "date", on_cards: true }),
  def("s", "Severity", { types: ["bug"] }),
];
const projects = [
  { id: "p1", name: "Marketing", path: "", paths: [], fields },
  { id: "p2", name: "Mori", path: "", paths: [] },
] as Project[];

const headline = (value: string) => ({
  id: "h",
  name: "Headline",
  type: "text" as const,
  value,
});

function ticketWith(overrides: Partial<Ticket> = {}): Ticket {
  return {
    id: "t1",
    reference: "T-KQ1",
    title: "Unify menus",
    body: "",
    status: "Todo",
    trashed: false,
    tags: [],
    project_id: "p1",
    plan_id: null,
    availability: null,
    parent: null,
    children: [],
    prerequisites: [],
    fields: [headline("Old words")],
    ...overrides,
  };
}

const line = (ticket: Ticket, availableProjects = projects) => (
  <TestOpenTicket ticket={ticket}>
    <StatusLineRegion>
      <TicketContextLine
        rail
        projects={availableProjects}
        plans={[]}
        work={
          {
            ticket,
            current: null,
            remove: vi.fn(),
            openLink: vi.fn(),
          } as unknown as LinkedWorkState
        }
        select={vi.fn()}
        onOpenSubtickets={vi.fn()}
      />
    </StatusLineRegion>
  </TestOpenTicket>
);

const saves = () =>
  vi.spyOn(client, "changeTicket").mockImplementation(async () => ticketWith());

const row = (name: string | RegExp) => screen.getByRole("button", { name });

test("filled, on-card and this type's fields show, and the rest wait", () => {
  render(line(ticketWith()));
  expect(row("Headline: Old words")).toBeTruthy();
  expect(row("Publish date: Empty")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /^Words/ })).toBeNull();
  fireEvent.click(row("1 empty field"));
  expect(row("Words: Empty")).toBeTruthy();
  // A field for another ticket type isn't offered.
  expect(screen.queryByRole("button", { name: /^Severity/ })).toBeNull();
  cleanup();
  render(line(ticketWith({ tags: ["bug"] })));
  expect(row("Severity: Empty")).toBeTruthy();
});

test("a projectless typed ticket offers its Workspace fields by stable type ID", () => {
  const type = {
    id: "bug-id",
    name: "Renamed Bug",
    color: "red",
    icon: "bug",
  } as const;
  render(
    <WorkspaceFieldColumns
      value={[
        def("severity", "Severity", { workspace: true, types: [type.id] }),
        def("budget", "Budget", { workspace: true, types: ["feature-id"] }),
      ]}
    >
      {line(ticketWith({ project_id: null, fields: [], ticket_type: type }))}
    </WorkspaceFieldColumns>,
  );
  expect(row("Severity: Empty")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /^Budget:/ })).toBeNull();
});

test("a Project without fields adds no rows, and folds kept values", () => {
  const { container } = render(
    line(ticketWith({ project_id: "p2", fields: [] })),
  );
  expect(container.querySelector("[data-field]")).toBeNull();
  cleanup();
  render(line(ticketWith({ project_id: "p2" })));
  fireEvent.click(row("Kept from Marketing · 1"));
  expect(screen.getByText("Old words")).toBeTruthy();
});

test("a Workspace field is editable without a Project under its Workspace field ID", async () => {
  const change = saves();
  const columns: ProjectField[] = [
    def("shared-area", "Area", { on_cards: true, workspace: true }),
  ];
  render(
    <WorkspaceFieldColumns value={columns}>
      {line(ticketWith({ project_id: null, fields: [] }))}
    </WorkspaceFieldColumns>,
  );
  fireEvent.click(row("Area: Empty"));
  const input = screen.getByRole("textbox", { name: "Area" });
  fireEvent.change(input, { target: { value: "Studio" } });
  await act(async () => fireEvent.keyDown(input, { key: "Enter" }));
  expect(change).toHaveBeenLastCalledWith("T-KQ1", {
    fields: { "shared-area": "Studio" },
    expected_fields: { "shared-area": null },
  });
});

test("a Project keeps Workspace fields and shows one Agent using its local presentation", () => {
  const workspace: ProjectField[] = [
    { ...def("area", "Area"), on_cards: true },
    { ...def("shared-agent", "Workspace lead"), type: "agent", on_cards: true },
  ];
  const local: Project = {
    ...projects[0]!,
    fields: [
      { ...def("local-agent", "Project lead"), type: "agent", on_cards: true },
      { ...def("local-note", "Project note"), on_cards: true },
    ],
  };
  render(
    <WorkspaceFieldColumns value={workspace}>
      {line(ticketWith({ fields: [] }), [local])}
    </WorkspaceFieldColumns>,
  );
  expect(screen.getAllByRole("button", { name: "Agent: Empty" })).toHaveLength(
    1,
  );
  expect(screen.getByText("Project lead")).toBeTruthy();
  expect(screen.queryByText("Workspace lead")).toBeNull();
  const earlier = row("Area: Empty");
  const later = row("Project note: Empty");
  expect(
    earlier.compareDocumentPosition(later) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
});

test("offline name collisions distinguish both ticket properties and save by ID", async () => {
  const change = saves();
  const shared = def("shared-area", "Area", {
    on_cards: true,
    workspace: true,
  });
  const local = {
    ...projects[0]!,
    fields: [
      def("local-area", "AREA", { on_cards: true }),
      def("unique", "Brief", { on_cards: true }),
    ],
  };
  render(
    <WorkspaceFieldColumns value={[shared]}>
      {line(ticketWith({ fields: [] }), [local])}
    </WorkspaceFieldColumns>,
  );
  expect(row("Area · Workspace: Empty")).toBeTruthy();
  expect(row("Brief: Empty")).toBeTruthy();
  fireEvent.click(row("AREA · Marketing: Empty"));
  const input = screen.getByRole("textbox", { name: "AREA · Marketing" });
  fireEvent.change(input, { target: { value: "Print" } });
  await act(async () => fireEvent.keyDown(input, { key: "Enter" }));
  expect(change).toHaveBeenLastCalledWith("T-KQ1", {
    fields: { "local-area": "Print" },
    expected_fields: { "local-area": null },
  });
});

test("Properties follow the Project's order and type limits and show values kept from an excluded Workspace field", () => {
  const workspace: ProjectField[] = [
    { ...def("area", "Area"), position: 10, on_cards: true },
    { ...def("deadline", "Deadline"), position: 20, on_cards: true },
  ];
  const local: Project = {
    ...projects[0]!,
    fields: [{ ...def("note", "Project note"), position: 40, on_cards: true }],
    field_overrides: [
      { id: "area", excluded: true },
      { id: "deadline", excluded: false, on_cards: false, types: ["bug"] },
      { id: "note", excluded: false, position: 15 },
    ],
  };
  render(
    <WorkspaceFieldColumns value={workspace}>
      {line(
        ticketWith({
          tags: ["bug"],
          fields: [
            { id: "area", name: "Area", type: "text", value: "Print studio" },
          ],
        }),
        [local],
      )}
    </WorkspaceFieldColumns>,
  );
  expect(
    screen.queryByRole("button", { name: "Area: Print studio" }),
  ).toBeNull();
  fireEvent.click(row("Kept from Workspace · 1"));
  expect(screen.getByText("Print studio")).toBeTruthy();
  const note = row("Project note: Empty");
  const deadline = row("Deadline: Empty");
  expect(
    note.compareDocumentPosition(deadline) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
});

test("Enter saves against the value edited, and a failed save keeps the text", async () => {
  const change = saves().mockRejectedValueOnce({
    code: "disk_full",
    message: "disk full",
  });
  const value = (ticket: Ticket) => (
    <StatusLineRegion>
      <TicketFieldValue
        rail
        ticket={ticket}
        field={fields[0]!}
        refresh={async () => {}}
      />
    </StatusLineRegion>
  );
  const { rerender } = render(value(ticketWith()));
  fireEvent.click(row("Headline: Old words"));
  const input = screen.getByRole("textbox", { name: "Headline" });
  fireEvent.change(input, { target: { value: "New words" } });
  // A change arriving while the person types doesn't replace their text.
  rerender(value(ticketWith({ fields: [headline("From another desktop")] })));
  expect((input as HTMLInputElement).value).toBe("New words");
  await act(async () => {
    fireEvent.keyDown(input, { key: "Enter" });
  });
  expect(change).toHaveBeenLastCalledWith("T-KQ1", {
    fields: { h: "New words" },
    expected_fields: { h: "Old words" },
  });
  expect((input as HTMLInputElement).value).toBe("New words");
  expect(screen.getByRole("alert").textContent).toContain("Not saved");
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: /Retry/ }));
  });
  expect(change).toHaveBeenLastCalledWith("T-KQ1", {
    fields: { h: "New words" },
    expected_fields: { h: "From another desktop" },
  });
  expect(screen.queryByRole("textbox")).toBeNull();
});

test("Escape leaves the value and gives the row the focus back", () => {
  const change = saves();
  render(line(ticketWith()));
  fireEvent.click(row("Headline: Old words"));
  const input = screen.getByRole("textbox", { name: "Headline" });
  fireEvent.change(input, { target: { value: "No" } });
  fireEvent.keyDown(input, { key: "Escape" });
  expect(document.activeElement).toBe(row("Headline: Old words"));
  expect(change).not.toHaveBeenCalled();
});

test("leaving the box saves it, and an emptied box clears", async () => {
  const change = saves();
  render(line(ticketWith()));
  fireEvent.click(row("Headline: Old words"));
  const input = screen.getByRole("textbox", { name: "Headline" });
  fireEvent.change(input, { target: { value: "" } });
  await act(async () => {
    fireEvent.blur(input);
  });
  expect(change).toHaveBeenLastCalledWith("T-KQ1", {
    fields: { h: null },
    expected_fields: { h: "Old words" },
  });
});

test("a checkbox ticks and can be undone", async () => {
  const change = saves();
  render(line(ticketWith()));
  await act(async () => {
    fireEvent.click(screen.getByRole("checkbox", { name: "Cleared" }));
  });
  expect(change).toHaveBeenLastCalledWith("T-KQ1", {
    fields: { c: true },
    expected_fields: { c: null },
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  });
  expect(change).toHaveBeenLastCalledWith("T-KQ1", {
    fields: { c: null },
    expected_fields: { c: true },
  });
});

test("a date is typed into the month's box", async () => {
  const change = saves();
  render(line(ticketWith()));
  fireEvent.click(row("Publish date: Empty"));
  const box = screen.getByRole("textbox", { name: "Date" });
  fireEvent.change(box, { target: { value: "2026-12-31" } });
  await act(async () => {
    fireEvent.keyDown(box, { key: "Enter" });
  });
  expect(change).toHaveBeenLastCalledWith("T-KQ1", {
    fields: { p: "2026-12-31" },
    expected_fields: { p: null },
  });
});

test("a card shows two values and says how many wait", () => {
  render(
    <CardFields
      fields={fields.map((field) => ({ ...field, on_cards: true }))}
      ticket={{
        fields: [
          headline("One"),
          { id: "w", name: "Words", type: "number", value: 450 },
          { id: "c", name: "Cleared", type: "checkbox", value: true },
        ],
      }}
    />,
  );
  expect(screen.getByText("Words")).toBeTruthy();
  expect(screen.getByText("+1")).toBeTruthy();
  expect(screen.queryByText("Cleared")).toBeNull();
});

test("Activity words a field's change by its type", () => {
  const entry = (from: string, to: string) => ({
    kind: "field:p",
    from_value: from,
    to_value: to,
    timestamp: "",
    editing_agent: null,
    field: { id: "p", name: "Publish date" },
  });
  const lookups = {
    project: () => undefined,
    plan: () => undefined,
    fieldType: () => "date" as const,
  };
  const year = new Date().getFullYear();
  expect(
    historySentence(entry(`${year}-12-04`, `${year}-12-11`), lookups),
  ).toMatch(/^Publish date: .*4.* → .*11/);
  expect(historySentence(entry(`${year}-12-04`, ""), lookups)).toBe(
    "Publish date cleared",
  );
});

test("On cards shows or hides a field on the Project's cards", async () => {
  const set = vi.spyOn(client, "setProjectFieldOnCards").mockResolvedValue();
  render(
    <TestReads>
      <OnCards project="p1" fields={fields} onError={vi.fn()} />
    </TestReads>,
  );
  fireEvent.click(row("On cards: Headline, Cleared, Publish date"));
  await act(async () => {
    fireEvent.click(screen.getByRole("option", { name: /Words/ }));
  });
  expect(set).toHaveBeenLastCalledWith("p1", "w", true);
});

test("a day picked in the month is what Retry sends", async () => {
  const change = saves().mockRejectedValueOnce({
    code: "conflict",
    message: "changed",
  });
  const value = (ticket: Ticket) => (
    <StatusLineRegion>
      <TicketFieldValue
        rail
        ticket={ticket}
        field={fields[3]!}
        refresh={async () => {}}
      />
    </StatusLineRegion>
  );
  const publish = (day: string) =>
    ticketWith({
      id: "t2",
      fields: [{ id: "p", name: "Publish date", type: "date", value: day }],
    });
  const { rerender } = render(value(publish("2026-12-04")));
  fireEvent.click(row(/^Publish date/));
  await act(async () => {
    fireEvent.click(row(/Dec 11/));
  });
  rerender(value(publish("2026-12-07")));
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: /Retry/ }));
  });
  expect(change).toHaveBeenLastCalledWith("T-KQ1", {
    fields: { p: "2026-12-11" },
    expected_fields: { p: "2026-12-07" },
  });
});

test("a second click waits for the first save", async () => {
  const change = vi
    .spyOn(client, "changeTicket")
    .mockReturnValue(new Promise(() => {}));
  render(line(ticketWith({ id: "t3" })));
  const box = screen.getByRole("checkbox", { name: "Cleared" });
  fireEvent.click(box);
  fireEvent.click(box);
  expect(change).toHaveBeenCalledTimes(1);
});

test.each([
  ["saves", false],
  ["fails", true],
])("text typed while a save runs stays when it %s", async (_, fails) => {
  let settle!: () => void;
  const change = saves().mockImplementationOnce(
    () =>
      new Promise((resolve, reject) => {
        settle = () =>
          fails
            ? reject({ code: "disk_full", message: "disk full" })
            : resolve(ticketWith({ id: `typing-${fails}` }));
      }),
  );
  render(line(ticketWith({ id: `typing-${fails}` })));
  fireEvent.click(row("Headline: Old words"));
  const input = screen.getByRole<HTMLInputElement>("textbox", {
    name: "Headline",
  });
  fireEvent.change(input, { target: { value: "First" } });
  fireEvent.keyDown(input, { key: "Enter" });
  fireEvent.change(input, { target: { value: "First and more" } });
  await act(async () => settle());
  expect(input.isConnected).toBe(true);
  expect(input.value).toBe("First and more");
  expect(!!screen.queryByRole("alert")).toBe(fails);
  await act(async () => {
    fireEvent.keyDown(input, { key: "Enter" });
  });
  expect(change).toHaveBeenLastCalledWith("T-KQ1", {
    fields: { h: "First and more" },
    expected_fields: { h: fails ? "Old words" : "First" },
  });
});

test("a day typed while a save runs stays in the box", async () => {
  let settle!: () => void;
  const change = saves().mockImplementationOnce(
    () => new Promise((resolve) => (settle = () => resolve(ticketWith()))),
  );
  render(line(ticketWith()));
  fireEvent.click(row("Publish date: Empty"));
  const box = screen.getByRole<HTMLInputElement>("textbox", { name: "Date" });
  fireEvent.change(box, { target: { value: "2026-12-30" } });
  fireEvent.keyDown(box, { key: "Enter" });
  fireEvent.change(box, { target: { value: "2026-12-31" } });
  await act(async () => settle());
  expect(box.isConnected).toBe(true);
  expect(box.value).toBe("2026-12-31");
  await act(async () => {
    fireEvent.keyDown(box, { key: "Enter" });
  });
  expect(change).toHaveBeenLastCalledWith("T-KQ1", {
    fields: { p: "2026-12-31" },
    expected_fields: { p: "2026-12-30" },
  });
});

test("Enter that ends a composed word saves no date", () => {
  const change = saves();
  render(line(ticketWith()));
  fireEvent.click(row("Publish date: Empty"));
  const box = screen.getByRole("textbox", { name: "Date" });
  fireEvent.change(box, { target: { value: "2026-12-31" } });
  fireEvent.keyDown(box, { key: "Enter", isComposing: true });
  expect(change).not.toHaveBeenCalled();
});

test.each([
  ["docs.example/paper-weights", "https://docs.example/paper-weights"],
  ["docs.example:8080?page=2", "https://docs.example:8080?page=2"],
  ["ticketd://document/abc", "ticketd://document/abc"],
  // No address: the core says what a link takes.
  ["see notes", "see notes"],
  ["me@docs.example", "me@docs.example"],
  ["3.5", "3.5"],
])("the link %j is saved as %j", async (typed, saved) => {
  const change = saves();
  render(
    <StatusLineRegion>
      <TicketFieldValue
        rail
        ticket={ticketWith({ id: typed, fields: [] })}
        field={def("l", "Brief", { type: "link" })}
        refresh={async () => {}}
      />
    </StatusLineRegion>,
  );
  fireEvent.click(row("Brief: Empty"));
  const input = screen.getByRole("textbox", { name: "Brief" });
  fireEvent.change(input, { target: { value: typed } });
  await act(async () => {
    fireEvent.keyDown(input, { key: "Enter" });
  });
  expect(change).toHaveBeenLastCalledWith("T-KQ1", {
    fields: { l: saved },
    expected_fields: { l: null },
  });
});

/** The first save waits until `settle` is called. */
function slowSave() {
  const held = { settle: (() => {}) as (how?: "fails") => void };
  const change = saves().mockImplementationOnce(
    () =>
      new Promise((resolve, reject) => {
        held.settle = (fails) =>
          fails
            ? reject({ code: "disk_full", message: "disk full" })
            : resolve(ticketWith());
      }),
  );
  return { change, held };
}

/** A box with "First" being saved and "Second" typed since. */
function typeWhileSaving(name: "Headline" | "Date", ticket: string) {
  const slow = slowSave();
  const [first, second] =
    name === "Date" ? ["2026-12-30", "2026-12-31"] : ["First", "Second"];
  render(line(ticketWith({ id: ticket })));
  const opener = name === "Date" ? "Publish date: Empty" : /^Headline/;
  fireEvent.click(row(opener));
  const box = screen.getByRole<HTMLInputElement>("textbox", { name });
  fireEvent.change(box, { target: { value: first } });
  fireEvent.keyDown(box, { key: "Enter" });
  fireEvent.change(box, { target: { value: second } });
  return { ...slow, box, opener, first, second };
}

test("text typed during a save is saved when the person has left", async () => {
  const { change, held, box } = typeWhileSaving("Headline", "left-text");
  act(() => box.blur());
  await act(async () => held.settle());
  expect(change).toHaveBeenLastCalledWith("T-KQ1", {
    fields: { h: "Second" },
    expected_fields: { h: "First" },
  });
  expect(screen.queryByRole("textbox")).toBeNull();
});

test("a day typed during a save is saved when the popover was closed", async () => {
  const { change, held, opener } = typeWhileSaving("Date", "left-day");
  fireEvent.click(row(opener));
  await act(async () => held.settle());
  expect(change).toHaveBeenLastCalledWith("T-KQ1", {
    fields: { p: "2026-12-31" },
    expected_fields: { p: "2026-12-30" },
  });
  expect(screen.queryByRole("textbox")).toBeNull();
});

test.each([
  ["Headline", "saves"],
  ["Headline", "fails"],
  ["Date", "saves"],
  ["Date", "fails"],
] as const)(
  "Escape in the %s box drops what isn't saved yet, when the save %s",
  async (name, how) => {
    const { change, held, box } = typeWhileSaving(name, `escape-${name}${how}`);
    fireEvent.keyDown(box, { key: "Escape" });
    await act(async () => held.settle(how === "fails" ? "fails" : undefined));
    expect(change).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("textbox")).toBeNull();
  },
);

test.each(["Headline", "Date"] as const)(
  "a failure after the person left the %s box keeps the text",
  async (name) => {
    const typed = typeWhileSaving(name, `gone-${name}`);
    if (name === "Date") fireEvent.click(row(typed.opener));
    else act(() => typed.box.blur());
    await act(async () => typed.held.settle("fails"));
    expect(typed.change).toHaveBeenCalledTimes(1);
    // The day's popover stays closed; the text box stands where it was.
    if (name === "Date") {
      expect(screen.queryByRole("textbox")).toBeNull();
      fireEvent.click(row(typed.opener));
    }
    expect(screen.getByRole<HTMLInputElement>("textbox", { name }).value).toBe(
      typed.second,
    );
  },
);

test("a day that fails to save after Escape says so, though the box was opened again", async () => {
  const { held, box, opener } = typeWhileSaving("Date", "reopened-day");
  fireEvent.keyDown(box, { key: "Escape" });
  fireEvent.click(row(opener));
  await act(async () => held.settle("fails"));
  expect(screen.getAllByText(/The disk is full/)).toHaveLength(1);
  expect(screen.getByRole<HTMLInputElement>("textbox").value).toBe("");
  expect(screen.queryByText(/Not saved/)).toBeNull();
});

test.each([
  ["saves", false],
  ["fails", true],
])(
  "the row waits for a save that Escape came too late for, when it %s",
  async (_, fails) => {
    const { change, held, box, opener } = typeWhileSaving(
      "Headline",
      `early-${fails}`,
    );
    fireEvent.keyDown(box, { key: "Escape" });
    fireEvent.click(row(opener));
    expect(screen.queryByRole("textbox")).toBeNull();
    await act(async () => held.settle(fails ? "fails" : undefined));
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(change).toHaveBeenCalledTimes(1);
    expect(screen.queryAllByText(/The disk is full/)).toHaveLength(+fails);
    expect(screen.queryByText(/Not saved/)).toBeNull();
    fireEvent.click(row(opener));
    expect(screen.getByRole("textbox", { name: "Headline" })).toBeTruthy();
  },
);

test("Escape that ends a composed word keeps the box", () => {
  render(line(ticketWith({ id: "composing" })));
  fireEvent.click(row(/^Headline/));
  const box = screen.getByRole("textbox", { name: "Headline" });
  fireEvent.keyDown(box, { key: "Escape", isComposing: true });
  expect(box.isConnected).toBe(true);
});
