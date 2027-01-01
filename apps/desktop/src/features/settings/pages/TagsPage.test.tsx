// @vitest-environment jsdom
import {
  fireEvent,
  render,
  screen,
  within,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { TagsPage } from "./TagsPage";
import { deferred } from "@/lib/workspace-reads/test-support";
import { TestReads } from "@/lib/workspace-reads/testing";
import { StatusLineRegion } from "@/components/ui/status-line";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const empty = { groups: [], tags: [], read_only: false };

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView = () => {};

afterEach(() => {
  invoke.mockReset();
});

test("Tags offers Retry before the first successful read and explains read-only access", async () => {
  invoke
    .mockRejectedValueOnce(new Error("Read failed"))
    .mockResolvedValue({ ...empty, read_only: true });
  render(
    <TestReads>
      <TagsPage />
    </TestReads>,
  );

  expect((await screen.findByRole("alert")).textContent).toContain(
    "Couldn't load tags",
  );
  expect(screen.queryByText("No groups yet")).toBeNull();
  expect(screen.queryByRole("button", { name: "New group" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  expect(await screen.findByText("No groups yet")).toBeTruthy();
  expect(screen.getByText("This workspace is read-only.")).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "New group" }).hasAttribute("disabled"),
  ).toBe(true);
});

test.each([
  { menu: "Type", otherColors: [], sample: "bug", color: "red" },
  {
    menu: "Other tags",
    otherColors: ["neutral", "green"],
    sample: "release",
    color: "green",
  },
  {
    menu: "Other tags",
    otherColors: ["neutral"],
    sample: "weekend",
    color: "red",
  },
  { menu: "Other tags", otherColors: [], sample: "tag", color: "red" },
])(
  "$menu Look previews the styles using $sample",
  async ({ menu, otherColors, sample, color }) => {
    invoke.mockResolvedValue({
      ...empty,
      groups: [{ id: "group-1", name: "Type", look: "tint" }],
      tags: [
        { id: "bug", name: "bug", group_id: "group-1", color: "neutral" },
        { id: "design", name: "design", group_id: "group-1", color: "purple" },
        ...otherColors.map((color, index) => ({
          id: index === 0 ? "weekend" : "release",
          name: index === 0 ? "weekend" : "release",
          group_id: null,
          color,
        })),
      ],
    });
    render(
      <TestReads>
        <TagsPage />
      </TestReads>,
    );

    fireEvent.keyDown(
      await screen.findByRole("button", { name: `${menu} actions` }),
      {
        key: "Enter",
      },
    );
    if (menu === "Type") {
      fireEvent.keyDown(await screen.findByRole("menuitem", { name: "Look" }), {
        key: "ArrowRight",
      });
    } else {
      expect(screen.queryByRole("menuitem", { name: "Look" })).toBeNull();
    }
    const solid = await screen.findByRole("menuitemradio", { name: "Solid" });
    expect(
      within(solid).getByText(sample).closest("[data-tag-color]"),
    ).toHaveProperty("dataset.tagColor", color);
  },
);

test.each([{ names: [] }, { names: ["bug"] }])(
  "Tags can undo a group created with tags $names",
  async ({ names }) => {
    const group = { id: "group-1", name: "Type" };
    const preview = {
      destination_name: group.name,
      affected_tickets: 0,
      basis: "preview-1",
      conflicts: [],
    };
    let creation: string | null = null;
    invoke.mockImplementation((command, args) => {
      if (command === "ticket_tag_vocabulary")
        return Promise.resolve(
          creation
            ? {
                ...empty,
                groups: [group],
                tags: names.map((name) => ({
                  id: name,
                  name,
                  group_id: group.id,
                })),
              }
            : empty,
        );
      if (command === "preview_ticket_tag_move")
        return Promise.resolve(preview);
      if (command === "apply_ticket_tag_move") {
        expect(args.change).toEqual({
          destination: { kind: "new_group", name: "Type", new_tags: names },
          tags: [],
        });
        expect(args.basis).toBe(preview.basis);
        creation = args.requestId;
        return Promise.resolve({ ...preview, changed_tickets: 0 });
      }
      if (command === "undo_ticket_tag_move") {
        expect(args.moveRequestId).toBe(creation);
        creation = null;
        return Promise.resolve(null);
      }
      throw new Error(`Unexpected command ${command}`);
    });
    render(
      <TestReads>
        <StatusLineRegion>
          <TagsPage />
        </StatusLineRegion>
      </TestReads>,
    );
    await screen.findByText("No groups yet");
    fireEvent.click(screen.getByRole("button", { name: "New group" }));
    const dialog = await screen.findByRole("dialog", { name: "New group" });
    fireEvent.change(within(dialog).getByLabelText("Name"), {
      target: { value: "Type" },
    });
    for (const name of names) {
      fireEvent.click(within(dialog).getByRole("button", { name: /^Tags/ }));
      const search = await screen.findByLabelText("Search tags");
      fireEvent.change(search, { target: { value: name } });
      fireEvent.click(
        await screen.findByRole("option", { name: `Create “${name}”` }),
      );
      fireEvent.keyDown(search, { key: "Escape" });
      await within(dialog).findByText("0 tickets get a Type.");
    }
    await waitFor(() =>
      expect(
        within(dialog)
          .getByRole("button", { name: "Create group" })
          .hasAttribute("disabled"),
      ).toBe(false),
    );
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Create group" }),
    );
    const section = await screen.findByRole("region", { name: "Type" });
    for (const name of names)
      expect(within(section).getByText(name)).toBeTruthy();
    expect(await screen.findByText("Created Type")).toBeTruthy();
    fireEvent.click(await screen.findByRole("button", { name: "Undo" }));
    expect(await screen.findByText("No groups yet")).toBeTruthy();
  },
);

test("Tags reviews a move, lets each ticket override a common choice and retries an interrupted apply", async () => {
  const group = { id: "group-1", name: "Type" };
  const bug = { id: "tag-1", name: "bug", group_id: null };
  const design = { id: "tag-2", name: "design", group_id: group.id };
  const preview = {
    destination_name: "Type",
    affected_tickets: 3,
    basis: "preview-1",
    conflicts: [
      {
        reference: "T-1",
        title: "Fix the picker",
        trashed: false,
        candidates: [bug, design],
      },
      {
        reference: "T-2",
        title: "Write the design notes",
        trashed: true,
        candidates: [bug, design],
      },
    ],
  };
  const apply = vi.fn(() => ({
    destination_name: "Type",
    affected_tickets: 3,
    changed_tickets: 2,
  }));
  let committed:
    { request: unknown; result: ReturnType<typeof apply> } | undefined;
  invoke.mockImplementation((command, args) => {
    if (command === "ticket_tag_vocabulary")
      return Promise.resolve({
        ...empty,
        groups: [group],
        tags: [committed ? { ...bug, group_id: group.id } : bug, design],
      });
    if (command === "preview_ticket_tag_move") return Promise.resolve(preview);
    if (command === "apply_ticket_tag_move") {
      expect(args.requestId).toEqual(expect.any(String));
      expect(args.requestId).not.toBe("");
      expect(args.choices).toEqual([
        { reference: "T-1", tag_id: bug.id },
        { reference: "T-2", tag_id: design.id },
      ]);
      if (!committed) {
        committed = { request: args, result: apply() };
        return Promise.reject(new Error("Response lost"));
      }
      expect(args).toEqual(committed.request);
      return Promise.resolve(committed.result);
    }
    throw new Error(`Unexpected command ${command}`);
  });
  render(
    <TestReads>
      <TagsPage />
    </TestReads>,
  );

  fireEvent.keyDown(
    await screen.findByRole("button", { name: "bug actions" }),
    {
      key: "Enter",
    },
  );
  fireEvent.click(await screen.findByRole("menuitemradio", { name: "Type" }));
  const dialog = await screen.findByRole("dialog", {
    name: "Move bug to Type?",
  });
  const move = within(dialog).getByRole("button", { name: "Move bug" });
  expect(move.hasAttribute("disabled")).toBe(true);
  expect(within(dialog).getByText("Fix the picker")).toBeTruthy();
  expect(within(dialog).getByText("In Trash")).toBeTruthy();
  expect(within(dialog).queryByRole("radio", { checked: true })).toBeNull();
  fireEvent.click(within(dialog).getByRole("button", { name: "Keep bug" }));
  fireEvent.click(
    within(within(dialog).getByRole("radiogroup", { name: /T-2/ })).getByRole(
      "radio",
      { name: "design" },
    ),
  );
  expect(move.hasAttribute("disabled")).toBe(false);
  fireEvent.click(move);
  expect(await within(dialog).findByRole("alert")).toBeTruthy();
  expect(apply).toHaveBeenCalledTimes(1);
  fireEvent.click(within(dialog).getByRole("button", { name: "Retry move" }));
  const section = await screen.findByRole("region", { name: "Type" });
  expect(await within(section).findByText("bug")).toBeTruthy();
  expect(apply).toHaveBeenCalledTimes(1);
});

test("New group previews distinct tickets and refreshes only the changed choices", async () => {
  const bug = { id: "tag-1", name: "bug", group_id: null };
  const design = { id: "tag-2", name: "design", group_id: null };
  const research = { id: "tag-3", name: "research", group_id: null };
  const one = {
    reference: "T-1",
    title: "Fix the picker",
    trashed: false,
    candidates: [bug, design, research],
  };
  const two = {
    reference: "T-2",
    title: "Update the settings copy",
    trashed: false,
    candidates: [bug, design],
  };
  let changed = false;
  invoke.mockImplementation((command, args) => {
    if (command === "ticket_tag_vocabulary") {
      return Promise.resolve({ ...empty, tags: [bug, design, research] });
    }
    if (command === "preview_ticket_tag_move") {
      return Promise.resolve({
        destination_name: "Type",
        affected_tickets: 2,
        basis: changed ? "preview-2" : "preview-1",
        conflicts: changed
          ? [{ ...one, candidates: [bug, design] }, two]
          : [one, two],
      });
    }
    if (command === "apply_ticket_tag_move") {
      expect(args.change.tags).toEqual(
        [bug, design, research].map(({ id, group_id }) => ({ id, group_id })),
      );
      changed = true;
      return Promise.reject({
        code: "review_changed",
        message: "Assignments changed",
      });
    }
    throw new Error(`Unexpected command ${command}`);
  });
  render(
    <TestReads>
      <TagsPage />
    </TestReads>,
  );
  await screen.findByText("No groups yet");
  fireEvent.click(screen.getByRole("button", { name: "New group" }));
  const form = await screen.findByRole("dialog", { name: "New group" });
  fireEvent.change(within(form).getByLabelText("Name"), {
    target: { value: "Type" },
  });
  fireEvent.click(within(form).getByRole("button", { name: /^Tags/ }));
  for (const name of ["bug", "design", "research"]) {
    fireEvent.click(await screen.findByRole("option", { name }));
  }
  fireEvent.keyDown(screen.getByLabelText("Search tags"), { key: "Escape" });
  expect(await within(form).findByText("2 tickets get a Type.")).toBeTruthy();
  fireEvent.click(within(form).getByRole("button", { name: "Create group" }));
  const review = await screen.findByRole("dialog", {
    name: "Each ticket keeps one type",
  });
  const ticketOne = within(review).getByRole("radiogroup", { name: /T-1/ });
  const ticketTwo = within(review).getByRole("radiogroup", { name: /T-2/ });
  expect(
    within(ticketOne).getByRole("radio", { name: "research" }),
  ).toBeTruthy();
  expect(
    within(ticketTwo).queryByRole("radio", { name: "research" }),
  ).toBeNull();
  fireEvent.click(within(ticketOne).getByRole("radio", { name: "bug" }));
  fireEvent.click(within(ticketTwo).getByRole("radio", { name: "bug" }));
  const create = within(review).getByRole("button", { name: "Create group" });
  fireEvent.click(create);
  expect(
    await within(review).findByText(/review the updated assignments/i),
  ).toBeTruthy();
  expect(within(ticketOne).queryByRole("radio", { checked: true })).toBeNull();
  expect(
    within(ticketTwo).getByRole("radio", { name: "bug", checked: true }),
  ).toBeTruthy();
  expect(
    within(review)
      .getByRole("button", { name: "Create group" })
      .hasAttribute("disabled"),
  ).toBe(true);
  fireEvent.click(within(review).getByRole("button", { name: "Cancel" }));
  expect(await screen.findByText("No groups yet")).toBeTruthy();
});

test("a move review reloads membership and keeps the chosen destination", async () => {
  const type = { id: "group-1", name: "Type" };
  const area = { id: "group-2", name: "Area" };
  const bug = { id: "tag-1", name: "bug", group_id: null };
  const design = { id: "tag-2", name: "design", group_id: type.id };
  const destination = { kind: "group", id: type.id };
  const conflict = {
    reference: "T-1",
    title: "Fix the picker",
    trashed: false,
    candidates: [bug, design],
  };
  let changed = false;
  let applied = false;
  invoke.mockImplementation((command, args) => {
    if (command === "ticket_tag_vocabulary") {
      return Promise.resolve({
        ...empty,
        groups: [type, area],
        tags: [
          { ...bug, group_id: applied ? type.id : changed ? area.id : null },
          design,
        ],
      });
    }
    if (command === "preview_ticket_tag_move") {
      expect(args.change).toEqual({
        destination,
        tags: [{ id: bug.id, group_id: changed ? area.id : null }],
      });
      return Promise.resolve({
        destination_name: "Type",
        affected_tickets: 1,
        basis: changed ? "fresh-preview" : "first-preview",
        conflicts: [conflict],
      });
    }
    if (command === "apply_ticket_tag_move") {
      if (!changed) {
        changed = true;
        return Promise.reject({
          code: "review_changed",
          message: "A tag changed groups",
        });
      }
      expect(args.change).toEqual({
        destination,
        tags: [{ id: bug.id, group_id: area.id }],
      });
      expect(args.basis).toBe("fresh-preview");
      applied = true;
      return Promise.resolve({
        destination_name: "Type",
        affected_tickets: 1,
        changed_tickets: 1,
      });
    }
    throw new Error(`Unexpected command ${command}`);
  });
  render(
    <TestReads>
      <TagsPage />
    </TestReads>,
  );
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "bug actions" }),
    {
      key: "Enter",
    },
  );
  fireEvent.click(await screen.findByRole("menuitemradio", { name: "Type" }));
  const dialog = await screen.findByRole("dialog", {
    name: "Move bug to Type?",
  });
  fireEvent.click(await within(dialog).findByRole("radio", { name: "bug" }));
  fireEvent.click(within(dialog).getByRole("button", { name: "Move bug" }));
  expect(
    await within(dialog).findByText(/review the updated assignments/i),
  ).toBeTruthy();
  fireEvent.click(within(dialog).getByRole("button", { name: "Move bug" }));
  const destinationGroup = await screen.findByRole("region", { name: "Type" });
  expect(await within(destinationGroup).findByText("bug")).toBeTruthy();
});

test("Add tag reuses a free tag and offers Undo without a conflict review", async () => {
  const group = { id: "group-1", name: "Type" };
  const bug = { id: "tag-1", name: "bug", group_id: null, usage_count: 1 };
  let applied: string | null = null;
  const preview = deferred<{
    destination_name: string;
    affected_tickets: number;
    basis: string;
    conflicts: [];
  }>();
  invoke.mockImplementation((command, args) => {
    if (command === "ticket_tag_vocabulary")
      return Promise.resolve({
        ...empty,
        groups: [group],
        tags: [applied ? { ...bug, group_id: group.id } : bug],
      });
    if (command === "preview_ticket_tag_move") {
      expect(args.change.tags).toEqual([{ id: bug.id, group_id: null }]);
      return preview.promise;
    }
    if (command === "apply_ticket_tag_move") {
      expect(args.choices).toEqual([]);
      applied = args.requestId;
      return Promise.resolve({
        destination_name: "Type",
        affected_tickets: 1,
        changed_tickets: 0,
      });
    }
    if (command === "undo_ticket_tag_move") {
      expect(args.moveRequestId).toBe(applied);
      applied = null;
      return Promise.resolve(null);
    }
    throw new Error(`Unexpected command ${command}`);
  });
  render(
    <TestReads>
      <StatusLineRegion>
        <TagsPage />
      </StatusLineRegion>
    </TestReads>,
  );
  const section = await screen.findByRole("region", { name: "Type" });
  const add = within(section).getByRole("button", { name: "Add tag" });
  fireEvent.click(add);
  const picker = await screen.findByRole("dialog", { name: "Tags to add" });
  expect(within(picker).getByLabelText("Search or create a tag")).toBeTruthy();
  const choice = within(picker).getByRole("option", { name: /bug/ });
  expect(within(choice).getByText("1 ticket")).toBeTruthy();
  fireEvent.click(choice);
  expect(add.getAttribute("aria-disabled")).toBe("true");
  const newGroup = screen.getByRole("button", { name: "New group" });
  expect(newGroup.getAttribute("aria-disabled")).toBe("true");
  fireEvent.click(newGroup);
  expect(screen.queryByRole("dialog", { name: "New group" })).toBeNull();
  preview.resolve({
    destination_name: "Type",
    affected_tickets: 1,
    basis: "preview-1",
    conflicts: [],
  });
  expect(await within(section).findByText("bug")).toBeTruthy();
  fireEvent.click(await screen.findByRole("button", { name: "Undo" }));
  expect(
    await screen.findByRole("region", { name: "Other tags" }),
  ).toBeTruthy();
  expect(within(section).queryByText("bug")).toBeNull();
});

test("Add tag shows the member's current group and returns focus after canceling a review", async () => {
  const type = { id: "group-1", name: "Type" };
  const area = { id: "group-2", name: "Area" };
  const design = { id: "tag-1", name: "design", group_id: type.id };
  const desktop = { id: "tag-2", name: "desktop", group_id: area.id };
  invoke.mockImplementation((command) => {
    if (command === "ticket_tag_vocabulary")
      return Promise.resolve({
        ...empty,
        groups: [type, area],
        tags: [design, desktop],
      });
    if (command === "preview_ticket_tag_move")
      return Promise.resolve({
        destination_name: "Type",
        affected_tickets: 1,
        basis: "preview-1",
        conflicts: [
          {
            reference: "T-1",
            title: "Fix the picker",
            trashed: false,
            candidates: [desktop, design],
          },
        ],
      });
    throw new Error(`Unexpected command ${command}`);
  });
  render(
    <TestReads>
      <TagsPage />
    </TestReads>,
  );
  const typeSection = await screen.findByRole("region", { name: "Type" });
  const add = within(typeSection).getByRole("button", { name: "Add tag" });
  fireEvent.click(add);
  const picker = await screen.findByRole("dialog", { name: "Tags to add" });
  expect(within(picker).queryByRole("option", { name: /design/ })).toBeNull();
  const choice = within(picker).getByRole("option", { name: /desktop/ });
  expect(within(choice).getByText("In Area")).toBeTruthy();
  fireEvent.click(choice);
  const review = await screen.findByRole("dialog", {
    name: "Move desktop to Type?",
  });
  expect(
    within(review)
      .getByRole("button", { name: "Move desktop" })
      .hasAttribute("disabled"),
  ).toBe(true);
  fireEvent.click(within(review).getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(document.activeElement).toBe(add));
  expect(
    invoke.mock.calls.some(([command]) => command === "apply_ticket_tag_move"),
  ).toBe(false);
});

test("Add tag preserves the search through a lost reply and retries the same request", async () => {
  const type = { id: "kind", name: "Type" };
  const tag = { id: "new", name: "bug", group_id: type.id };
  const design = { id: "existing", name: "design", group_id: type.id };
  const first = deferred<typeof tag>();
  let request: unknown;
  invoke.mockImplementation((command, args) => {
    if (command === "ticket_tag_vocabulary")
      return Promise.resolve({
        ...empty,
        groups: [type],
        tags: request ? [design, tag] : [design],
      });
    if (command === "add_ticket_tag_to_group") {
      if (!request) {
        expect(args).toEqual({
          groupId: type.id,
          name: "bug",
          requestId: expect.any(String),
        });
        request = args;
        return first.promise;
      }
      expect(args).toEqual(request);
      return Promise.resolve(tag);
    }
    throw new Error(`Unexpected command ${command}`);
  });
  render(
    <TestReads>
      <StatusLineRegion>
        <TagsPage />
      </StatusLineRegion>
    </TestReads>,
  );
  const group = await screen.findByRole("region", { name: "Type" });
  fireEvent.click(within(group).getByRole("button", { name: "Add tag" }));
  const picker = await screen.findByRole("dialog", { name: "Tags to add" });
  const search = within(picker).getByLabelText<HTMLInputElement>(
    "Search or create a tag",
  );
  fireEvent.change(search, { target: { value: " DESIGN " } });
  expect(within(picker).queryByRole("option", { name: /Create/ })).toBeNull();
  fireEvent.change(search, { target: { value: "bug" } });
  fireEvent.click(within(picker).getByRole("option", { name: "Create “bug”" }));
  fireEvent.keyDown(search, { key: "Escape" });
  expect(screen.getByRole("dialog", { name: "Tags to add" })).toBe(picker);
  expect(search.value).toBe("bug");
  first.reject(new Error("Response lost"));
  expect(await within(picker).findByRole("alert")).toBeTruthy();
  expect(search.value).toBe("bug");
  fireEvent.click(within(picker).getByRole("button", { name: "Retry" }));
  expect(await within(group).findByText("bug")).toBeTruthy();
  expect(screen.getByText("Added bug to Type")).toBeTruthy();
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("a conflict-free move keeps its review and focus while retrying an interrupted apply", async () => {
  const group = { id: "group-1", name: "Type" };
  const bug = { id: "tag-1", name: "bug", group_id: null };
  const preview = {
    destination_name: "Type",
    affected_tickets: 0,
    basis: "preview-1",
    conflicts: [],
  };
  const result = { ...preview, changed_tickets: 0 };
  const retry = deferred<typeof result>();
  let request: unknown;
  let applied = false;
  invoke.mockImplementation((command, args) => {
    if (command === "ticket_tag_vocabulary")
      return Promise.resolve({
        ...empty,
        groups: [group],
        tags: [applied ? { ...bug, group_id: group.id } : bug],
      });
    if (command === "preview_ticket_tag_move") return Promise.resolve(preview);
    if (command === "apply_ticket_tag_move") {
      if (!request) {
        request = args;
        return Promise.reject(new Error("Response lost"));
      }
      expect(args).toEqual(request);
      return retry.promise;
    }
    throw new Error(`Unexpected command ${command}`);
  });
  render(
    <TestReads>
      <TagsPage />
    </TestReads>,
  );
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "bug actions" }),
    { key: "Enter" },
  );
  fireEvent.click(await screen.findByRole("menuitemradio", { name: "Type" }));
  const dialog = await screen.findByRole("dialog", {
    name: "Move bug to Type?",
  });
  expect(
    within(dialog).getByText("The other 0 tickets with bug just move."),
  ).toBeTruthy();
  const button = within(dialog).getByRole("button", { name: "Retry move" });
  button.focus();
  fireEvent.click(button);
  expect(screen.getByRole("dialog", { name: "Move bug to Type?" })).toBe(
    dialog,
  );
  expect(document.activeElement).toBe(button);
  expect(button.getAttribute("aria-disabled")).toBe("true");
  applied = true;
  retry.resolve(result);
  const destination = await screen.findByRole("region", { name: "Type" });
  expect(await within(destination).findByText("bug")).toBeTruthy();
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("New group skips preview for filter names and unlocks the draft after a definitive refusal", async () => {
  const apply = vi
    .fn<(name: string, requestId: string) => Promise<unknown>>()
    .mockRejectedValueOnce({
      code: "conflict",
      message: "The name Type is already in use",
    })
    .mockResolvedValue({
      destination_name: "Category",
      affected_tickets: 0,
      changed_tickets: 0,
    });
  invoke.mockImplementation((command, args) => {
    if (command === "ticket_tag_vocabulary") return Promise.resolve(empty);
    if (command === "preview_ticket_tag_move") {
      return Promise.resolve({
        destination_name: args.change.destination.name,
        affected_tickets: 0,
        basis: "preview-1",
        conflicts: [],
      });
    }
    if (command === "apply_ticket_tag_move")
      return apply(args.change.destination.name, args.requestId);
    throw new Error(`Unexpected command ${command}`);
  });
  render(
    <TestReads>
      <TagsPage />
    </TestReads>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "New group" }));
  const dialog = await screen.findByRole("dialog", { name: "New group" });
  const name = within(dialog).getByLabelText<HTMLInputElement>("Name");
  const create = within(dialog).getByRole("button", { name: "Create group" });
  for (const filter of [
    "sTaTuS",
    "Availability",
    "Plan",
    "Project",
    "Tags",
    "Parent",
  ]) {
    fireEvent.change(name, { target: { value: ` ${filter} ` } });
    expect(create).toHaveProperty("disabled", true);
    expect(
      within(dialog).getByText(
        `${filter} is already a filter. Choose another name.`,
      ),
    ).toBeTruthy();
  }
  expect(
    invoke.mock.calls.some(
      ([command]) => command === "preview_ticket_tag_move",
    ),
  ).toBe(false);
  fireEvent.change(name, { target: { value: "Type" } });
  await waitFor(() => expect(create).toHaveProperty("disabled", false));
  fireEvent.click(create);
  expect(await within(dialog).findByRole("alert")).toBeTruthy();
  expect(name.value).toBe("Type");
  expect(name.disabled).toBe(false);
  expect(
    within(dialog).queryByRole("button", { name: "Retry creation" }),
  ).toBeNull();
  fireEvent.change(name, { target: { value: "Category" } });
  await waitFor(() => expect(create).toHaveProperty("disabled", false));
  fireEvent.click(create);
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(apply.mock.calls).toEqual([
    ["Type", expect.any(String)],
    ["Category", expect.any(String)],
  ]);
  expect(apply.mock.calls[0]?.[1]).not.toBe(apply.mock.calls[1]?.[1]);
});

test("a tag opens its Appearance page and Escape restores focus to the row", async () => {
  const tag = {
    id: "tag-1",
    name: "bug",
    group_id: "group-1",
    color: "neutral",
    description: "Worked before",
    usage_count: 2,
  };
  invoke.mockImplementation((command, input) => {
    if (command === "ticket_tag_vocabulary")
      return Promise.resolve({
        ...empty,
        groups: [{ id: "group-1", name: "Type", look: "tint" }],
        tags: [tag],
      });
    if (command === "update_ticket_tag_color") {
      tag.color = input.color;
      return Promise.resolve();
    }
    if (command === "update_ticket_tag_description") {
      tag.description = input.description;
      return Promise.resolve();
    }
    throw new Error(`Unexpected command ${command}`);
  });
  render(
    <TestReads>
      <TagsPage />
    </TestReads>,
  );
  const row = await screen.findByRole("button", { name: "Edit bug" });
  expect(screen.getByText("Tickets 2")).toBeTruthy();
  row.focus();
  fireEvent.click(row);
  expect(screen.getByRole("heading", { name: "bug" })).toBeTruthy();
  expect(screen.getByRole("textbox", { name: "Description" })).toHaveProperty(
    "value",
    "Worked before",
  );
  fireEvent.click(screen.getByRole("radio", { name: "Red" }));
  expect(await screen.findByText("Red")).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("update_ticket_tag_color", {
    id: "tag-1",
    color: "red",
  });
  const description = screen.getByRole("textbox", { name: "Description" });
  fireEvent.change(description, { target: { value: "  Stopped working   " } });
  fireEvent.keyDown(description, { key: "Enter" });
  expect(invoke).toHaveBeenCalledWith("update_ticket_tag_description", {
    id: "tag-1",
    description: "Stopped working",
  });
  fireEvent.keyDown(window, { key: "Escape" });
  expect(await screen.findByRole("button", { name: "Edit bug" })).toBe(
    document.activeElement,
  );
  expect(await screen.findByText("Stopped working")).toBeTruthy();
});

test("Back waits on a description save and keeps the failed draft for retry", async () => {
  const tag = {
    id: "tag-1",
    name: "bug",
    group_id: null,
    description: "Worked before",
  };
  let rejectSave: (reason: Error) => void = () => {};
  const interrupted = new Promise<void>((_, reject) => {
    rejectSave = reject;
  });
  const update = vi
    .fn<(description: string) => Promise<void>>()
    .mockReturnValueOnce(interrupted)
    .mockImplementation(async (description) => {
      tag.description = description;
    });
  invoke.mockImplementation((command, input) => {
    if (command === "ticket_tag_vocabulary")
      return Promise.resolve({ ...empty, tags: [tag] });
    if (command === "update_ticket_tag_description") {
      return update(input.description);
    }
    throw new Error(`Unexpected command ${command}`);
  });
  render(
    <TestReads>
      <TagsPage />
    </TestReads>,
  );
  const row = await screen.findByRole("button", { name: "Edit bug" });
  fireEvent.click(row);
  const input = screen.getByRole("textbox", { name: "Description" });
  fireEvent.change(input, { target: { value: "Keep this draft" } });
  fireEvent.blur(input);
  fireEvent.click(screen.getByRole("button", { name: "Back to Tags" }));
  expect(screen.getByRole("heading", { name: "bug" })).toBeTruthy();
  expect(update).toHaveBeenCalledExactlyOnceWith("Keep this draft");

  rejectSave(new Error("Could not save"));
  expect((await screen.findByRole("alert")).textContent).toContain(
    "save the tag description",
  );
  expect(input).toHaveProperty("value", "Keep this draft");
  fireEvent.keyDown(window, { key: "Escape" });
  expect(await screen.findByRole("button", { name: "Edit bug" })).toBe(
    document.activeElement,
  );
  expect(screen.getByText("Keep this draft")).toBeTruthy();
});

test("Discard changes leaves a failed description edit without another save", async () => {
  const tag = {
    id: "tag-1",
    name: "bug",
    group_id: null,
    description: "Worked before",
  };
  const update = vi.fn().mockRejectedValue(new Error("Could not save"));
  invoke.mockImplementation((command, input) => {
    if (command === "ticket_tag_vocabulary")
      return Promise.resolve({ ...empty, tags: [tag] });
    if (command === "update_ticket_tag_description")
      return update(input.description);
    throw new Error(`Unexpected command ${command}`);
  });
  render(
    <TestReads>
      <TagsPage />
    </TestReads>,
  );
  const row = await screen.findByRole("button", { name: "Edit bug" });
  fireEvent.click(row);
  const input = screen.getByRole("textbox", { name: "Description" });
  fireEvent.change(input, { target: { value: "Failed draft" } });
  fireEvent.keyDown(input, { key: "Enter" });
  await screen.findByRole("alert");

  const discard = screen.getByRole("button", { name: "Discard changes" });
  fireEvent.blur(input, { relatedTarget: discard });
  fireEvent.click(discard);
  expect(row).toBe(document.activeElement);
  expect(screen.getByText("Worked before")).toBeTruthy();
  expect(update).toHaveBeenCalledExactlyOnceWith("Failed draft");
  fireEvent.click(row);
  expect(screen.getByRole("textbox", { name: "Description" })).toHaveProperty(
    "value",
    "Worked before",
  );
});

test("tag Appearance preserves uploaded artwork on cancellation or rejection, then sets or clears a glyph", async () => {
  const image = {
    kind: "image",
    png: "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAADklEQVR4nGP4z8CVAsIADqUC2zXyb1QAAAAASUVORK5CYII=",
  };
  const tag = {
    id: "tag-1",
    name: "bug",
    group_id: "group-1",
    icon: image,
  };
  invoke.mockImplementation((command, input) => {
    if (command === "ticket_tag_vocabulary")
      return Promise.resolve({
        ...empty,
        groups: [{ id: "group-1", name: "Type" }],
        tags: [tag],
      });
    if (command === "update_ticket_tag_icon") {
      tag.icon = input.icon;
      return Promise.resolve();
    }
    throw new Error(`Unexpected command ${command}`);
  });
  render(
    <TestReads>
      <TagsPage />
    </TestReads>,
  );

  fireEvent.click(await screen.findByRole("button", { name: "Edit bug" }));
  const iconButton = screen.getByRole("button", {
    name: "Icon: Uploaded image",
  });
  expect(iconButton.querySelector("img")?.src).toBe(
    `data:image/png;base64,${image.png}`,
  );
  fireEvent.click(iconButton);
  expect(
    await screen.findByRole("button", { name: "Replace image…" }),
  ).toBeTruthy();
  fireEvent.keyDown(screen.getByLabelText("Search icons"), { key: "Escape" });
  const file = screen.getByLabelText("Choose a tag image");
  fireEvent.change(file, { target: { files: [] } });
  expect(iconButton.getAttribute("aria-label")).toBe("Icon: Uploaded image");
  fireEvent.change(file, {
    target: {
      files: [new File(["text"], "wrong.txt", { type: "text/plain" })],
    },
  });
  expect((await screen.findByRole("alert")).textContent).toContain(
    "Choose a PNG, JPEG, WebP, GIF or SVG image",
  );
  expect(iconButton.getAttribute("aria-label")).toBe("Icon: Uploaded image");

  // Searching a keyword and pressing Enter saves the glyph's name at once.
  fireEvent.click(iconButton);
  const search = await screen.findByLabelText("Search icons");
  fireEvent.change(search, { target: { value: "priority" } });
  fireEvent.keyDown(search, { key: "Enter" });
  expect(invoke).toHaveBeenCalledWith("update_ticket_tag_icon", {
    id: "tag-1",
    icon: { kind: "builtin", glyph: "flag" },
  });
  const flag = await screen.findByRole("button", { name: "Icon: Flag" });
  fireEvent.click(flag);
  expect(
    await screen.findByRole("button", { name: "Upload image…" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "No icon" }));
  expect(
    await screen.findByRole("button", { name: "Icon: No icon" }),
  ).toBeTruthy();
});

test("tag Appearance shows the saved icon while the vocabulary reload is pending", async () => {
  const tag = { id: "tag-1", name: "bug", group_id: "group-1" };
  const vocabulary = {
    ...empty,
    groups: [{ id: "group-1", name: "Type" }],
    tags: [tag],
  };
  let saved = false;
  let finishSave: (() => void) | undefined;
  let finishReload: ((value: unknown) => void) | undefined;
  invoke.mockImplementation((command) => {
    if (command === "ticket_tag_vocabulary") {
      if (!saved) return Promise.resolve(vocabulary);
      return new Promise((resolve) => {
        finishReload = resolve;
      });
    }
    if (command === "update_ticket_tag_icon") {
      saved = true;
      return new Promise<void>((resolve) => {
        finishSave = resolve;
      });
    }
    throw new Error(`Unexpected command ${command}`);
  });
  render(
    <TestReads>
      <TagsPage />
    </TestReads>,
  );

  fireEvent.click(await screen.findByRole("button", { name: "Edit bug" }));
  const iconButton = screen.getByRole("button", { name: "Icon: No icon" });
  iconButton.focus();
  fireEvent.click(iconButton);
  const search = await screen.findByLabelText("Search icons");
  fireEvent.change(search, { target: { value: "beetle" } });
  fireEvent.keyDown(search, { key: "Enter" });
  try {
    // Busy, not disabled, so focus can return to the button while the pick saves.
    await vi.waitFor(() => expect(document.activeElement).toBe(iconButton));
    expect(iconButton.getAttribute("aria-busy")).toBe("true");
    finishSave?.();
    await vi.waitFor(() => expect(finishReload).toBeTypeOf("function"));
    expect(
      await screen.findByRole("button", { name: "Icon: Beetle" }),
    ).toBeTruthy();
    expect(document.activeElement).toBe(iconButton);
  } finally {
    finishSave?.();
    finishReload?.({
      ...vocabulary,
      tags: [{ ...tag, icon: { kind: "builtin", glyph: "bug" } }],
    });
  }
});

// A closing popover stays mounted for its exit animation (Radix Presence) and is
// made inert; a browser then drops the focus inside it on the body at once.
// Radix gives the Icon button focus only when the exit ends.
test.each([
  { when: "before", finishFirst: "save" },
  { when: "after", finishFirst: "exit" },
])(
  "a pick returns focus to the Icon button when the save resolves $when the exit ends",
  async ({ finishFirst }) => {
    vi.stubGlobal("CSS", { escape: (value: string) => value });
    const actualStyle = window.getComputedStyle;
    vi.spyOn(window, "getComputedStyle").mockImplementation(
      (element, pseudo) => {
        const native = actualStyle(element, pseudo);
        if (!element.hasAttribute("data-slot")) return native;
        return new Proxy(native, {
          get(target, key) {
            if (key === "animationName")
              return element.getAttribute("data-state") === "closed"
                ? "test-exit"
                : "test-enter";
            const value: unknown = Reflect.get(target, key, target);
            return typeof value === "function" ? value.bind(target) : value;
          },
        });
      },
    );
    const dropFocusInInert = new MutationObserver((records) => {
      for (const { target } of records)
        if (target.contains(document.activeElement))
          (document.activeElement as HTMLElement).blur();
    });
    dropFocusInInert.observe(document.body, {
      attributes: true,
      attributeFilter: ["inert"],
      subtree: true,
    });
    const tag = { id: "tag-1", name: "bug", group_id: "group-1" };
    const vocabulary = {
      ...empty,
      groups: [{ id: "group-1", name: "Type" }],
      tags: [tag],
    };
    let saved = false;
    let finishSave: (() => void) | undefined;
    invoke.mockImplementation((command) => {
      if (command === "ticket_tag_vocabulary")
        return Promise.resolve(
          saved
            ? {
                ...vocabulary,
                tags: [{ ...tag, icon: { kind: "builtin", glyph: "bug" } }],
              }
            : vocabulary,
        );
      if (command === "update_ticket_tag_icon")
        return new Promise<void>((resolve) => {
          finishSave = () => {
            saved = true;
            resolve();
          };
        });
      throw new Error(`Unexpected command ${command}`);
    });
    try {
      render(
        <TestReads>
          <TagsPage />
        </TestReads>,
      );

      fireEvent.click(await screen.findByRole("button", { name: "Edit bug" }));
      const iconButton = screen.getByRole("button", { name: "Icon: No icon" });
      iconButton.focus();
      fireEvent.click(iconButton);
      const search = await screen.findByLabelText("Search icons");
      const picker = search.closest('[data-slot="popover-content"]')!;
      fireEvent.change(search, { target: { value: "beetle" } });
      fireEvent.keyDown(search, { key: "Enter" });
      await vi.waitFor(() => expect(picker.hasAttribute("inert")).toBe(true));
      await vi.waitFor(() => expect(finishSave).toBeTypeOf("function"));
      const finishExit = () => {
        const event = new Event("animationend", { bubbles: true });
        Object.defineProperty(event, "animationName", { value: "test-exit" });
        fireEvent(picker, event);
      };
      if (finishFirst === "save") {
        finishSave?.();
        await screen.findByRole("button", { name: "Icon: Beetle" });
        finishExit();
      } else {
        finishExit();
        await vi.waitFor(() => expect(picker.isConnected).toBe(false));
        await vi.waitFor(() => expect(document.activeElement).toBe(iconButton));
        finishSave?.();
        await screen.findByRole("button", { name: "Icon: Beetle" });
      }
      await vi.waitFor(() => expect(picker.isConnected).toBe(false));
      expect(iconButton.isConnected).toBe(true);
      await vi.waitFor(() => expect(document.activeElement).toBe(iconButton));
    } finally {
      dropFocusInInert.disconnect();
      vi.restoreAllMocks();
      vi.unstubAllGlobals();
    }
  },
);

test("Tags keeps converted definitions for Documents and Files while hiding ticket-only aliases", async () => {
  invoke.mockResolvedValue({
    ...empty,
    groups: [{ id: "type", name: "Type", scope: ["tickets"] }],
    tags: [
      {
        id: "a",
        name: "ticket-only",
        group_id: "type",
        converted_to_type: true,
      },
      {
        id: "b",
        name: "shared",
        group_id: "type",
        converted_to_type: true,
        document_usage_count: 1,
        file_usage_count: 2,
      },
      { id: "c", name: "ordinary", group_id: "type", usage_count: 3 },
    ],
  });
  render(
    <TestReads>
      <TagsPage />
    </TestReads>,
  );
  const tags = await screen.findByRole("list", { name: "Type" });
  expect(within(tags).queryByText("ticket-only")).toBeNull();
  const shared = within(tags).getByText("shared").closest('[role="listitem"]');
  expect(shared?.textContent).toContain("Documents 1");
  expect(shared?.textContent).toContain("Files 2");
  expect(shared?.textContent).not.toContain("Tickets 0");
  expect(within(tags).getByText("Tickets 3")).toBeTruthy();
});
