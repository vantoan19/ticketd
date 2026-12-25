// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import CompareDialog from "./CompareDialog";

afterEach(cleanup);

it.each([
  ["a link definition", (to: string) => `[a]: https://${to}.example`],
  ["a footnote", (to: string) => `[^1]: ${to}`],
  ["raw HTML", (to: string) => `<div>${to}</div>`],
])("keeps a change to %s from either side", (_, block) => {
  const text = (kept: string, other: string) => ({
    title: "Title",
    summary: "",
    // A block nobody changed keeps the two changes apart.
    body: `${other}\n\nMiddle.\n\n${kept}`,
  });
  for (const mine of [true, false]) {
    const base = text(block("one"), "Text.");
    const changed = text(block("two"), "Text.");
    const elsewhere = text(block("one"), "Text, more.");
    const onSave = vi.fn();
    render(
      <CompareDialog
        base={base}
        draft={mine ? changed : elsewhere}
        saved={mine ? elsewhere : changed}
        onClose={vi.fn()}
        onSave={onSave}
        returnFocus={{ current: null }}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(onSave.mock.calls[0]?.[0].body).toBe(
      text(block("two"), "Text, more.").body,
    );
    cleanup();
  }
});
