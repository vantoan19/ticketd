// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render as renderUI,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { useState, type ReactElement } from "react";
import { StatusLineRegion } from "@/components/ui/status-line";
import { type Ticket } from "@/lib/api/client";
import { TicketProperties } from "./TicketProperties";
import { TestReads } from "@/lib/workspace-reads/testing";

function render(ui: ReactElement) {
  return renderUI(ui, { wrapper: TestReads });
}

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView = () => {};
const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);
afterEach(() => {
  cleanup();
  bridge.invoke.mockReset();
});

test("the tag picker replaces a group's value and offers guarded Undo", async () => {
  const original: Ticket = {
    id: "1",
    reference: "T-KQ1",
    title: "Ticket",
    body: "",
    status: "Todo",
    tags: ["bug", "urgent"],
    project_id: null,
    plan_id: null,
    trashed: false,
    availability: null,
    parent: null,
    children: [],
    prerequisites: [],
  };
  const group = { id: "type", name: "Type" };
  const save = vi.fn(async (args: { nextTagId: string | null }) => ({
    ...original,
    tags: args.nextTagId === null ? ["urgent"] : [args.nextTagId, "urgent"],
  }));
  bridge.invoke.mockImplementation(async (command: string, args) => {
    if (command === "ticket_tag_vocabulary")
      return {
        groups: [group],
        tags: ["bug", "design"].map((value) => ({
          id: value,
          name: value,
          group_id: group.id,
        })),
        read_only: false,
      };
    if (command === "search_tags") return ["bug", "design", "urgent"];
    if (command === "show_ticket") return original;
    if (command === "set_ticket_tag_group_value") return save(args);
    if (command === "remove_tag") return { ...original, tags: ["bug"] };
    return [];
  });
  function Harness() {
    const [ticket, setTicket] = useState(original);
    return (
      <StatusLineRegion>
        <TicketProperties
          ticket={ticket}
          projects={[]}
          plans={[]}
          onSaved={setTicket}
          refresh={async () => {}}
        />
      </StatusLineRegion>
    );
  }
  render(<Harness />);
  fireEvent.click(screen.getByRole("button", { name: "Tags: bug, urgent" }));
  await screen.findByRole("option", { name: "No type" });
  const current = screen.getByRole("option", { name: "bug" });
  expect(current.getAttribute("aria-checked")).toBe("true");
  fireEvent.click(current);
  await waitFor(() =>
    expect(save).toHaveBeenNthCalledWith(1, {
      reference: "T-KQ1",
      groupId: "type",
      expectedTagId: "bug",
      nextTagId: "bug",
    }),
  );
  await waitFor(() =>
    expect(current.getAttribute("aria-disabled")).toBe("false"),
  );
  expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
  fireEvent.click(screen.getByRole("option", { name: "design" }));
  expect(
    await screen.findByText("Changed T-KQ1 from bug to design"),
  ).toBeTruthy();
  expect(
    screen.getByRole("option", { name: "design" }).getAttribute("aria-checked"),
  ).toBe("true");
  expect(save).toHaveBeenNthCalledWith(2, {
    reference: "T-KQ1",
    groupId: "type",
    expectedTagId: "bug",
    nextTagId: "design",
  });
  fireEvent.click(await screen.findByRole("button", { name: "Undo" }));
  await waitFor(() =>
    expect(save).toHaveBeenNthCalledWith(3, {
      reference: "T-KQ1",
      groupId: "type",
      expectedTagId: "design",
      nextTagId: "bug",
    }),
  );
  await waitFor(() =>
    expect(
      screen.getByRole("option", { name: "bug" }).getAttribute("aria-checked"),
    ).toBe("true"),
  );
  const empty = screen.getByRole("option", { name: "No type" });
  fireEvent.click(empty);
  expect(await screen.findByText("Removed bug from T-KQ1")).toBeTruthy();
  expect(empty.getAttribute("aria-checked")).toBe("true");
  expect(save).toHaveBeenNthCalledWith(4, {
    reference: "T-KQ1",
    groupId: "type",
    expectedTagId: "bug",
    nextTagId: null,
  });
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await waitFor(() =>
    expect(save).toHaveBeenNthCalledWith(5, {
      reference: "T-KQ1",
      groupId: "type",
      expectedTagId: null,
      nextTagId: "bug",
    }),
  );
  const urgent = screen.getByRole("option", { name: "urgent" });
  expect(urgent.getAttribute("aria-checked")).toBe("true");
  fireEvent.click(urgent);
  await waitFor(() =>
    expect(
      screen
        .getByRole("option", { name: "urgent" })
        .getAttribute("aria-checked"),
    ).toBe("false"),
  );
});
test.each([
  [new Error("Database busy; retry"), "The result couldn't be confirmed", true],
  [
    {
      code: "project_archived",
      message: "Project is archived. Reactivate it, or choose another project.",
    },
    "Couldn't move T-KQ1 to Project. Project is archived. Reactivate it, or choose another project.",
    false,
  ],
])(
  "keeps the saved project when the change is refused",
  async (reason, message, retry) => {
    bridge.invoke.mockRejectedValue(reason);
    render(
      <TicketProperties
        ticket={{
          id: "1",
          reference: "T-KQ1",
          title: "Ticket",
          body: "",
          status: "Todo",
          tags: [],
          project_id: null,
          plan_id: null,
          trashed: false,
          availability: null,
          parent: null,
          children: [],
          prerequisites: [],
        }}
        projects={[{ id: "p", name: "Project", path: "/p", paths: [] }]}
        plans={[]}
        onSaved={() => {}}
        refresh={async () => {}}
      />,
    );
    fireEvent.click(
      screen.getByRole("button", { name: /Project: No project/ }),
    );
    const search = await screen.findByLabelText("Search projects");
    fireEvent.change(search, {
      target: { value: "Project" },
    });
    fireEvent.keyDown(search, {
      key: "Enter",
    });
    await waitFor(() =>
      expect(screen.getByRole("alert").textContent).toContain(message),
    );
    expect(Boolean(screen.queryByRole("button", { name: "Retry" }))).toBe(
      retry,
    );
    await waitFor(() =>
      expect(document.activeElement).toBe(
        screen.getByRole("button", { name: /Project: No project/ }),
      ),
    );
  },
);

test("the Project property groups the current archive and explains other archived matches", async () => {
  bridge.invoke.mockResolvedValue([]);
  render(
    <TicketProperties
      ticket={{
        id: "1",
        reference: "T-KQ1",
        title: "Ticket",
        body: "",
        status: "Todo",
        tags: [],
        project_id: "current",
        plan_id: null,
        trashed: false,
        availability: null,
        parent: null,
        children: [],
        prerequisites: [],
      }}
      projects={[
        { id: "current", name: "Saved", path: "", paths: [], archived: true },
        { id: "hidden", name: "Old", path: "", paths: [], archived: true },
        { id: "active", name: "Open", path: "", paths: [] },
      ]}
      plans={[]}
      onSaved={() => {}}
      refresh={async () => {}}
    />,
  );
  const property = screen.getByRole("button", {
    name: "Project: Saved (archived)",
  });
  fireEvent.click(property);
  const search = await screen.findByLabelText("Search projects");
  const saved = screen.getByRole("option", { name: "Saved", selected: true });
  expect(saved.getAttribute("aria-checked")).toBe("true");
  expect(screen.getByText("Archived")).toBeTruthy();
  expect(screen.getAllByRole("option").map((item) => item.textContent)).toEqual(
    ["Open", "Saved", "No project"],
  );
  fireEvent.change(search, { target: { value: "Old" } });
  expect(
    await screen.findByText(
      "Old is archived. Reactivate it on the Projects page to link it.",
    ),
  ).toBeTruthy();
  expect(screen.queryByRole("option")).toBeNull();
});

test("a duplicate links to its canonical ticket beside the status, even in trash", () => {
  const open = vi.fn();
  render(
    <TicketProperties
      ticket={{
        id: "1",
        reference: "T-KQ1",
        title: "Ticket",
        body: "",
        status: "Duplicate",
        tags: [],
        project_id: null,
        plan_id: null,
        trashed: true,
        availability: null,
        parent: null,
        children: [],
        prerequisites: [],
        duplicate_of: "T-KQ9",
      }}
      projects={[]}
      plans={[]}
      onSaved={() => {}}
      refresh={async () => {}}
      onOpenTicket={open}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Duplicate of T-KQ9" }));
  expect(open).toHaveBeenCalledWith("T-KQ9");
});

test("choosing Duplicate from the status menu opens the duplicate review instead of saving", async () => {
  Object.assign(Element.prototype, {
    hasPointerCapture: () => false,
    setPointerCapture: () => {},
    releasePointerCapture: () => {},
  });
  bridge.invoke.mockResolvedValue({});
  render(
    <TicketProperties
      ticket={{
        id: "1",
        reference: "T-KQ1",
        title: "Ticket",
        body: "",
        status: "Todo",
        tags: [],
        project_id: null,
        plan_id: null,
        trashed: false,
        availability: null,
        parent: null,
        children: [],
        prerequisites: [],
      }}
      projects={[]}
      plans={[]}
      onSaved={() => {}}
      refresh={async () => {}}
    />,
  );
  fireEvent.keyDown(screen.getByRole("combobox", { name: "Status: Todo" }), {
    key: "Enter",
  });
  fireEvent.click(
    await screen.findByRole("option", { name: "Mark as duplicate…" }),
  );
  expect(
    await screen.findByRole("heading", { name: "Mark T-KQ1 as a duplicate" }),
  ).toBeTruthy();
  expect(bridge.invoke).not.toHaveBeenCalledWith(
    "change_ticket",
    expect.anything(),
  );
});

test("a Duplicate ticket's status menu checks Duplicate, never the action", async () => {
  Object.assign(Element.prototype, {
    hasPointerCapture: () => false,
    setPointerCapture: () => {},
    releasePointerCapture: () => {},
  });
  bridge.invoke.mockResolvedValue({});
  render(
    <TicketProperties
      ticket={{
        id: "1",
        reference: "T-KQ1",
        title: "Ticket",
        body: "",
        status: "Duplicate",
        duplicate_of: "T-KQ9",
        tags: [],
        project_id: null,
        plan_id: null,
        trashed: false,
        availability: null,
        parent: null,
        children: [],
        prerequisites: [],
      }}
      projects={[]}
      plans={[]}
      onSaved={() => {}}
      refresh={async () => {}}
    />,
  );
  fireEvent.keyDown(
    screen.getByRole("combobox", { name: "Status: Duplicate" }),
    { key: "Enter" },
  );
  const current = await screen.findByRole("option", { name: "Duplicate" });
  expect(current.getAttribute("aria-selected")).toBe("true");
  const action = screen.getByRole("option", {
    name: "Change canonical ticket…",
  });
  expect(action.getAttribute("aria-selected")).toBe("false");
  expect(
    screen.queryByRole("option", { name: "Mark as duplicate…" }),
  ).toBeNull();
});

test("changing the status of a duplicate asks before removing its link", async () => {
  Object.assign(Element.prototype, {
    hasPointerCapture: () => false,
    setPointerCapture: () => {},
    releasePointerCapture: () => {},
  });
  bridge.invoke.mockResolvedValue({});
  render(
    <TicketProperties
      ticket={{
        id: "1",
        reference: "T-KQ1",
        title: "Ticket",
        body: "",
        status: "Duplicate",
        tags: [],
        project_id: null,
        plan_id: null,
        trashed: false,
        availability: null,
        parent: null,
        children: [],
        prerequisites: [],
        duplicate_of: "T-KQ8",
      }}
      projects={[]}
      plans={[]}
      onSaved={() => {}}
      refresh={async () => {}}
    />,
  );
  fireEvent.keyDown(
    screen.getByRole("combobox", { name: "Status: Duplicate" }),
    { key: "Enter" },
  );
  fireEvent.click(await screen.findByRole("option", { name: "Todo" }));
  expect(
    await screen.findByText("T-KQ8", {
      selector: ".duplicate-leave-reference",
    }),
  ).toBeTruthy();
  expect(bridge.invoke).not.toHaveBeenCalledWith(
    "change_ticket",
    expect.anything(),
  );
  fireEvent.click(screen.getByRole("button", { name: "Change status" }));
  await waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith(
      "change_ticket",
      expect.objectContaining({
        patch: expect.objectContaining({ status: "Todo" }),
      }),
    ),
  );
});

test("a trashed ticket's rail stays readable and cannot be changed", () => {
  bridge.invoke.mockResolvedValue([]);
  render(
    <TicketProperties
      ticket={{
        id: "1",
        reference: "T-KQ1",
        title: "Ticket",
        body: "",
        status: "Todo",
        tags: [],
        project_id: null,
        plan_id: null,
        trashed: true,
        availability: null,
        parent: null,
        children: [],
        prerequisites: [],
      }}
      projects={[]}
      plans={[]}
      onSaved={() => {}}
      refresh={async () => {}}
    />,
  );
  // One notice in the document says In Trash; the rail keeps its shape and
  // its values stay readable but cannot be changed.
  expect(screen.queryByRole("note")).toBeNull();
  const project = screen.getByRole("button", { name: "Project: No project" });
  expect(project).toHaveProperty("disabled", true);
  expect(project.getAttribute("data-readonly")).not.toBeNull();
});

test("focus returns to the Status trigger after a status change", async () => {
  Object.assign(Element.prototype, {
    hasPointerCapture: () => false,
    setPointerCapture: () => {},
    releasePointerCapture: () => {},
  });
  bridge.invoke.mockResolvedValue({});
  render(
    <TicketProperties
      ticket={{
        id: "1",
        reference: "T-KQ1",
        title: "Ticket",
        body: "",
        status: "Todo",
        tags: [],
        project_id: null,
        plan_id: null,
        trashed: false,
        availability: null,
        parent: null,
        children: [],
        prerequisites: [],
      }}
      projects={[]}
      plans={[]}
      onSaved={() => {}}
      refresh={async () => {}}
    />,
  );
  let savedFrom: Element | null = null;
  const trigger = screen.getByRole("combobox", { name: "Status: Todo" });
  trigger.focus();
  fireEvent.keyDown(trigger, { key: "Enter" });
  const option = await screen.findByRole("option", { name: "In progress" });
  option.focus();
  // A browser drops focus to the page once the list closes and the trigger
  // is disabled while saving; jsdom does not, so do it after Radix has settled.
  bridge.invoke.mockImplementationOnce(async () => {
    savedFrom = document.activeElement;
    await new Promise((resolve) => setTimeout(resolve, 50));
    if (document.activeElement instanceof HTMLElement)
      document.activeElement.blur();
    return {};
  });
  fireEvent.keyDown(option, { key: "Enter" });
  await waitFor(() => expect(savedFrom).not.toBeNull());
  expect((savedFrom as HTMLElement | null)?.closest("aside")).toBeNull();
  await waitFor(() => expect(document.activeElement).toBe(trigger));
});

test("focus returns to the Status trigger while a closing option still holds focus", async () => {
  Object.assign(Element.prototype, {
    hasPointerCapture: () => false,
    setPointerCapture: () => {},
    releasePointerCapture: () => {},
  });
  bridge.invoke.mockResolvedValue({});
  render(
    <TicketProperties
      ticket={{
        id: "1",
        reference: "T-KQ1",
        title: "Ticket",
        body: "",
        status: "Todo",
        tags: [],
        project_id: null,
        plan_id: null,
        trashed: false,
        availability: null,
        parent: null,
        children: [],
        prerequisites: [],
      }}
      projects={[]}
      plans={[]}
      onSaved={() => {}}
      refresh={async () => {}}
    />,
  );
  let savedFrom: Element | null = null;
  const trigger = screen.getByRole("combobox", { name: "Status: Todo" });
  trigger.focus();
  fireEvent.keyDown(trigger, { key: "Enter" });
  const option = await screen.findByRole("option", { name: "In progress" });
  option.focus();
  // A browser drops focus to the page once the list closes and the trigger
  // is disabled while saving; jsdom does not, so do it after Radix has settled.
  bridge.invoke.mockImplementationOnce(async () => {
    savedFrom = document.activeElement;
    await new Promise((resolve) => setTimeout(resolve, 50));
    // Focus is still on a closing list option when the save settles.
    const list = document.body.appendChild(document.createElement("div"));
    list.setAttribute("role", "listbox");
    const closing = list.appendChild(document.createElement("div"));
    closing.tabIndex = -1;
    closing.focus();
    return {};
  });
  fireEvent.keyDown(option, { key: "Enter" });
  await waitFor(() => expect(savedFrom).not.toBeNull());
  expect((savedFrom as HTMLElement | null)?.closest("aside")).toBeNull();
  await waitFor(() => expect(document.activeElement).toBe(trigger));
});

test("rail properties cap .rail-tags at 4 and open a portal 2-column popover on +N", async () => {
  const tags = ["one", "two", "three", "four", "five", "six"];
  const { container } = render(
    <TicketProperties
      ticket={{
        id: "t-cap",
        reference: "T-KQ9",
        title: "Tag cap",
        body: "",
        status: "Todo",
        tags,
        project_id: null,
        plan_id: null,
        trashed: false,
        availability: null,
        parent: null,
        children: [],
        prerequisites: [],
      }}
      projects={[]}
      plans={[]}
      onSaved={() => {}}
      refresh={async () => {}}
    />,
  );

  expect(container.querySelectorAll(".rail-tags > *")).toHaveLength(4);
  expect(screen.queryByText("five")).toBeNull();
  const more = screen.getByRole("button", { name: "Show all 6 tags" });
  expect(more.closest(".rail-tags")).toBeNull();

  fireEvent.click(more);
  const popover = await screen.findByRole("dialog", { name: "All tags" });
  expect(popover.getAttribute("data-tag-columns")).toBe("2");
  for (const tag of tags) {
    expect(within(popover).getByText(tag)).toBeTruthy();
  }
});
