// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { TagsPage } from "./TagsPage";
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
  cleanup();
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
    "Couldn't load workspace tags",
  );
  expect(screen.queryByText("No tag groups yet")).toBeNull();
  expect(
    screen.getByRole("button", { name: "New group" }).hasAttribute("disabled"),
  ).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  expect(await screen.findByText("No tag groups yet")).toBeTruthy();
  expect(screen.getByText("This workspace is read-only.")).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "New group" }).hasAttribute("disabled"),
  ).toBe(true);
});

test("Tags creates a group and reads its saved tags back", async () => {
  const group = { id: "group-1", name: "Type" };
  invoke.mockImplementation((command) => {
    if (command === "ticket_tag_vocabulary") return Promise.resolve(empty);
    throw new Error(`Unexpected command ${command}`);
  });
  render(
    <TestReads>
      <TagsPage />
    </TestReads>,
  );
  await screen.findByText("No tag groups yet");
  fireEvent.click(screen.getByRole("button", { name: "New group" }));
  const dialog = await screen.findByRole("dialog", { name: "New group" });
  fireEvent.change(within(dialog).getByLabelText("Group name"), {
    target: { value: "Type" },
  });
  fireEvent.click(within(dialog).getByRole("button", { name: /^Tags/ }));
  const search = await screen.findByLabelText("Search tags");
  fireEvent.change(search, { target: { value: "bug" } });
  fireEvent.click(await screen.findByRole("option", { name: "Create “bug”" }));
  fireEvent.keyDown(search, { key: "Escape" });
  invoke.mockImplementation((command) => {
    if (command === "create_ticket_tag_group") return Promise.resolve(group);
    if (command === "ticket_tag_vocabulary")
      return Promise.resolve({
        ...empty,
        groups: [group],
        tags: [{ id: "tag-1", name: "bug", group_id: group.id }],
      });
    throw new Error(`Unexpected command ${command}`);
  });
  fireEvent.click(within(dialog).getByRole("button", { name: "Create group" }));
  const section = await screen.findByRole("region", { name: "Type" });
  expect(invoke).toHaveBeenCalledWith("create_ticket_tag_group", {
    name: "Type",
    tags: ["bug"],
  });
  expect(within(section).getByText("bug")).toBeTruthy();
});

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

  fireEvent.keyDown(await screen.findByRole("button", { name: "Move bug" }), {
    key: "Enter",
  });
  fireEvent.click(await screen.findByRole("menuitem", { name: "Type" }));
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
  await screen.findByText("No tag groups yet");
  fireEvent.click(screen.getByRole("button", { name: "New group" }));
  const form = await screen.findByRole("dialog", { name: "New group" });
  fireEvent.change(within(form).getByLabelText("Group name"), {
    target: { value: "Type" },
  });
  fireEvent.click(within(form).getByRole("button", { name: /^Tags/ }));
  for (const name of ["bug", "design", "research"]) {
    fireEvent.click(await screen.findByRole("option", { name }));
  }
  fireEvent.keyDown(screen.getByLabelText("Search tags"), { key: "Escape" });
  expect(
    await within(form).findByText("2 tickets get a value in Type."),
  ).toBeTruthy();
  fireEvent.click(within(form).getByRole("button", { name: "Create group" }));
  const review = await screen.findByRole("dialog", {
    name: "Choose tags for Type",
  });
  const ticketOne = within(review).getByRole("radiogroup", { name: /T-1/ });
  const ticketTwo = within(review).getByRole("radiogroup", { name: /T-2/ });
  expect(
    within(ticketOne).getByRole("radio", { name: "research" }),
  ).toBeTruthy();
  expect(
    within(ticketTwo).queryByRole("radio", { name: "research" }),
  ).toBeNull();
  fireEvent.click(within(review).getByRole("button", { name: "Keep bug" }));
  const create = within(review).getByRole("button", { name: "Create group" });
  fireEvent.click(create);
  expect(
    await within(review).findByText(/review the updated tickets/i),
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
  expect(await screen.findByText("No tag groups yet")).toBeTruthy();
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
  fireEvent.keyDown(await screen.findByRole("button", { name: "Move bug" }), {
    key: "Enter",
  });
  fireEvent.click(await screen.findByRole("menuitem", { name: "Type" }));
  const dialog = await screen.findByRole("dialog", {
    name: "Move bug to Type?",
  });
  fireEvent.click(await within(dialog).findByRole("radio", { name: "bug" }));
  fireEvent.click(within(dialog).getByRole("button", { name: "Move bug" }));
  expect(
    await within(dialog).findByText(/review the updated tickets/i),
  ).toBeTruthy();
  fireEvent.click(within(dialog).getByRole("button", { name: "Move bug" }));
  const destinationGroup = await screen.findByRole("region", { name: "Type" });
  expect(await within(destinationGroup).findByText("bug")).toBeTruthy();
});

test("Add tag reuses a free tag and offers Undo without a conflict review", async () => {
  const group = { id: "group-1", name: "Type" };
  const bug = { id: "tag-1", name: "bug", group_id: null };
  let applied: string | null = null;
  invoke.mockImplementation((command, args) => {
    if (command === "ticket_tag_vocabulary")
      return Promise.resolve({
        ...empty,
        groups: [group],
        tags: [applied ? { ...bug, group_id: group.id } : bug],
      });
    if (command === "preview_ticket_tag_move") {
      expect(args.change.tags).toEqual([{ id: bug.id, group_id: null }]);
      return Promise.resolve({
        destination_name: "Type",
        affected_tickets: 1,
        basis: "preview-1",
        conflicts: [],
      });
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
  fireEvent.click(within(section).getByRole("button", { name: "Add tag" }));
  const dialog = await screen.findByRole("dialog", { name: "Add tag to Type" });
  fireEvent.click(within(dialog).getByRole("button", { name: "Tag: none" }));
  fireEvent.click(await screen.findByRole("option", { name: "bug" }));
  fireEvent.keyDown(screen.getByLabelText("Search tags"), { key: "Escape" });
  expect(
    await within(dialog).findByText("1 ticket gets a value in Type."),
  ).toBeTruthy();
  fireEvent.click(within(dialog).getByRole("button", { name: "Add tag" }));
  expect(await within(section).findByText("bug")).toBeTruthy();
  fireEvent.click(await screen.findByRole("button", { name: "Undo" }));
  expect(
    await screen.findByRole("region", { name: "Other tags" }),
  ).toBeTruthy();
  expect(within(section).queryByText("bug")).toBeNull();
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
  const row = await screen.findByRole("button", { name: "Open bug" });
  expect(screen.getByText("2 tickets")).toBeTruthy();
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
  expect(await screen.findByRole("button", { name: "Open bug" })).toBe(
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
  const row = await screen.findByRole("button", { name: "Open bug" });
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
  expect(await screen.findByRole("button", { name: "Open bug" })).toBe(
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
  const row = await screen.findByRole("button", { name: "Open bug" });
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

  fireEvent.click(await screen.findByRole("button", { name: "Open bug" }));
  const preview = screen.getByRole("radio", { name: "Uploaded image" });
  expect(preview.getAttribute("aria-checked")).toBe("true");
  expect(preview.querySelector("img")?.src).toBe(
    `data:image/png;base64,${image.png}`,
  );
  expect(screen.getByRole("button", { name: "Replace image…" })).toBeTruthy();
  const file = screen.getByLabelText("Choose a tag image");
  fireEvent.change(file, { target: { files: [] } });
  expect(preview.getAttribute("aria-checked")).toBe("true");
  fireEvent.change(file, {
    target: {
      files: [new File(["text"], "wrong.txt", { type: "text/plain" })],
    },
  });
  expect((await screen.findByRole("alert")).textContent).toContain(
    "Choose a PNG, JPEG, WebP, GIF or SVG image",
  );
  expect(preview.getAttribute("aria-checked")).toBe("true");

  fireEvent.click(screen.getByRole("radio", { name: "Bug" }));
  expect(
    await screen.findByRole("radio", { name: "Bug", checked: true }),
  ).toBeTruthy();
  expect(screen.getByRole("button", { name: "Upload image…" })).toBeTruthy();
  fireEvent.click(screen.getByRole("radio", { name: "No icon" }));
  expect(
    await screen.findByRole("radio", { name: "No icon", checked: true }),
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
      return Promise.resolve();
    }
    throw new Error(`Unexpected command ${command}`);
  });
  render(
    <TestReads>
      <TagsPage />
    </TestReads>,
  );

  fireEvent.click(await screen.findByRole("button", { name: "Open bug" }));
  const glyph = screen.getByRole("radio", { name: "Bug" });
  glyph.focus();
  fireEvent.click(glyph);
  try {
    await vi.waitFor(() => expect(finishReload).toBeTypeOf("function"));
    expect(
      await screen.findByRole("radio", { name: "Bug", checked: true }),
    ).toBeTruthy();
    expect(document.activeElement).toBe(glyph);
    expect(
      screen
        .getByRole("radiogroup", { name: "Icon" })
        .getAttribute("aria-disabled"),
    ).toBe("true");
  } finally {
    finishReload?.({
      ...vocabulary,
      tags: [{ ...tag, icon: { kind: "builtin", glyph: "bug" } }],
    });
  }
});
