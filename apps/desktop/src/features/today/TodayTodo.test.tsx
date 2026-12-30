// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { TodayRow } from "@/lib/api/today";
import { useState, type ReactNode } from "react";
import { TestReads } from "@/lib/workspace-reads/testing";
import { TodayGiveMenu } from "./TodayGivePicker";
import type { GiveChoice } from "./use-today-recipients";
import { TodayTodo } from "./TodayTodo";

afterEach(cleanup);

const day = "2026-12-29";
const title = "Read https://example.com/brief";
const timestamp = "2026-12-29T12:00:00Z";
const row: TodayRow = {
  todo: {
    id: "brief",
    target: { type: "text", words: title },
    note: null,
    bucket: { date: day },
    rank: 0,
    origin: {
      id: "brief",
      actor: null,
      created_at: timestamp,
      device_label: null,
      checkout_label: null,
      channel: null,
      source_label: null,
    },
    delegation: null,
    updated_at: timestamp,
    revision: "1",
    deleted_at: null,
  },
  source: {
    title,
    reference: null,
    trashed: false,
    missing: false,
    status: null,
  },
  tick: null,
};

function List({
  onSchedule = () => {},
  give,
  disabled = false,
}: {
  onSchedule?: (bucket: TodayRow["todo"]["bucket"]) => void;
  give?: ReactNode;
  disabled?: boolean;
}) {
  const [expanded, setExpanded] = useState(false);
  return (
    <ul>
      <TodayTodo
        row={row}
        day={day}
        planned
        expanded={expanded}
        disabled={disabled}
        give={give}
        busy={false}
        error={undefined}
        titleRef={() => {}}
        onToggle={() => setExpanded(!expanded)}
        onClose={() => setExpanded(false)}
        onKeyDown={() => {}}
        onTick={() => {}}
        onRestore={undefined}
        onEdit={async () => true}
        onRemove={() => {}}
        onSchedule={onSchedule}
        onDeleteReminder={undefined}
        onOpenRecord={undefined}
        onDragStart={() => {}}
        onDragEnd={() => {}}
        onDragOver={() => {}}
        onDrop={() => {}}
      />
    </ul>
  );
}

test("the row menu opens its date picker and schedules a custom day", async () => {
  const onSchedule = vi.fn();
  render(<List onSchedule={onSchedule} />);
  const trigger = screen.getByRole("button", { name: title });
  trigger.focus();
  fireEvent.keyDown(trigger, { key: "F10", shiftKey: true });
  expect(
    screen.getAllByRole("menuitem").map((item) => item.textContent),
  ).toEqual([
    "Edit",
    "Open link",
    "Tick",
    "Do today",
    "Another day",
    "Create ticket from this",
    "Delete",
  ]);

  fireEvent.click(screen.getByRole("menuitem", { name: "Another day" }));
  const dateField = await screen.findByLabelText("Pick a date");
  await waitFor(() =>
    expect(
      dateField.closest('[role="dialog"]')?.contains(document.activeElement),
    ).toBe(true),
  );
  fireEvent.change(dateField, { target: { value: "2027-01-25" } });
  expect(onSchedule).toHaveBeenCalledWith({ date: "2027-01-25" });
});

test("the row menu delegates through the existing agent picker", async () => {
  const choice: GiveChoice = {
    to: { kind: "app", id: "codex" },
    name: "Codex",
    harness: "codex",
    busy: false,
  };
  const onChoose = vi.fn();
  const agentPicker = (disabled: boolean) => (
    <TodayGiveMenu
      reference={null}
      title={title}
      choices={[choice]}
      disabled={disabled}
      onChoose={onChoose}
    />
  );
  const { rerender } = render(<List give={agentPicker(false)} />, {
    wrapper: TestReads,
  });
  fireEvent.contextMenu(screen.getByRole("button", { name: title }));
  const give = screen.getByRole("menuitem", { name: "Give to agent" });
  give.focus();
  fireEvent.keyDown(give, { key: "ArrowRight" });
  fireEvent.click(await screen.findByRole("menuitem", { name: "Codex" }));
  expect(onChoose).toHaveBeenCalledExactlyOnceWith(choice);

  rerender(<List give={agentPicker(true)} disabled />);
  fireEvent.contextMenu(screen.getByRole("button", { name: title }));
  expect(
    screen
      .getByRole("menuitem", { name: "Give to agent" })
      .getAttribute("aria-disabled"),
  ).toBe("true");
  expect(
    screen
      .getByRole("menuitem", { name: "Another day" })
      .getAttribute("aria-disabled"),
  ).toBe("true");
});
