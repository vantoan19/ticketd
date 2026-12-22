// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { Trash2, AlertTriangle } from "lucide-react";
import { afterEach, expect, test, vi } from "vitest";
import { DialogShell } from "@/components/ui/dialog-shell";
import { isMacPlatform } from "@/lib/platform";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(cleanup);

test("a destructive confirm opens on Cancel and takes one of the three sizes", () => {
  render(
    <DialogShell
      open
      onOpenChange={vi.fn()}
      title="Move T-FV10 to Trash?"
      size="sm"
      primaryLabel="Move to Trash"
      primaryVariant="destructive"
      blockedReason={null}
      onSubmit={vi.fn()}
    />,
  );
  const dialog = screen.getByRole("dialog", { name: "Move T-FV10 to Trash?" });
  expect(dialog.getAttribute("data-size")).toBe("sm");
  const close = within(dialog).getByRole("button", { name: "Close" });
  expect(close.getAttribute("data-size")).toBe("icon-compact");
  expect(close.parentElement?.className).toContain("top-4");
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Cancel" }),
  );
});

test("Escape that confirms an IME candidate does not close the dialog", () => {
  const onOpenChange = vi.fn();
  render(
    <DialogShell
      open
      onOpenChange={onOpenChange}
      title="Add tag"
      primaryLabel="Add tag"
      blockedReason={null}
      onSubmit={vi.fn()}
    >
      <input aria-label="Tag" />
    </DialogShell>,
  );
  fireEvent.keyDown(screen.getByRole("textbox"), {
    key: "Escape",
    isComposing: true,
  });
  expect(onOpenChange).not.toHaveBeenCalled();
  fireEvent.keyDown(screen.getByRole("textbox"), { key: "Escape" });
  expect(onOpenChange).toHaveBeenCalledWith(false);
});

test("the form shortcut submits only a valid, idle dialog outside IME composition", () => {
  const submit = vi.fn();
  const dialog = (blockedReason: string | null, busy = false) => (
    <DialogShell
      open
      onOpenChange={vi.fn()}
      title="New record"
      primaryLabel="Create record"
      blockedReason={blockedReason}
      busy={busy}
      submitShortcut
      onSubmit={submit}
    >
      <input aria-label="Name" />
    </DialogShell>
  );
  const { rerender } = render(dialog("Add a name to continue."));
  const chord = {
    key: "Enter",
    metaKey: isMacPlatform(),
    ctrlKey: !isMacPlatform(),
  };
  const input = screen.getByRole("textbox", { name: "Name" });
  fireEvent.keyDown(input, chord);
  rerender(dialog(null, true));
  fireEvent.keyDown(input, chord);
  rerender(dialog(null));
  fireEvent.keyDown(input, { ...chord, isComposing: true });
  expect(submit).not.toHaveBeenCalled();

  const primary = screen.getByRole("button", { name: "Create record" });
  expect(primary.getAttribute("aria-keyshortcuts")).toBe(
    isMacPlatform() ? "Meta+Enter" : "Control+Enter",
  );
  expect(primary.textContent).toContain(isMacPlatform() ? "⌘↵" : "Ctrl+Enter");
  fireEvent.keyDown(input, chord);
  expect(submit).toHaveBeenCalledOnce();
});

test("a failed submit keeps the dialog open with the error above the footer", () => {
  render(
    <DialogShell
      open
      onOpenChange={vi.fn()}
      title="Add tag"
      primaryLabel="Add tag"
      primaryShortcut="dialog-submit-form"
      blockedReason={null}
      footerNote="Adds to 3 tickets."
      error="Couldn't add the tag. The workspace is read-only."
      onSubmit={vi.fn()}
    >
      <input aria-label="Tag" />
    </DialogShell>,
  );
  const dialog = screen.getByRole("dialog", { name: "Add tag" });
  expect(within(dialog).getByRole("alert").textContent).toContain("read-only");
  expect(within(dialog).getByText("Adds to 3 tickets.")).toBeTruthy();
  // The key hint is drawn inside the primary but is not part of its name.
  const primary = within(dialog).getByRole("button", { name: "Add tag" });
  expect(primary).toBeTruthy();
  const hint = primary.querySelector('[data-slot="button-key-hint"]');
  expect(hint?.textContent).toBe(isMacPlatform() ? "⌘↵" : "Ctrl+Enter");
  expect(hint?.getAttribute("aria-hidden")).toBe("true");
  expect(document.activeElement).toBe(screen.getByRole("textbox"));
});

test("supports primaryIcon, titleIcon, and titleDot without changing accessible names", () => {
  const { rerender } = render(
    <DialogShell
      open
      onOpenChange={vi.fn()}
      title="Delete agent?"
      titleDot="attention"
      size="sm"
      primaryLabel="Delete"
      primaryIcon={<Trash2 />}
      primaryVariant="destructive"
      blockedReason={null}
      onSubmit={vi.fn()}
    />,
  );
  const dialog = screen.getByRole("dialog", { name: "Delete agent?" });
  const heading = within(dialog).getByRole("heading", {
    name: "Delete agent?",
  });
  const dot = heading.querySelector('[data-slot="status-dot"]');
  expect(dot?.getAttribute("data-tone")).toBe("attention");
  expect(dot?.getAttribute("aria-hidden")).toBe("true");

  const primary = within(dialog).getByRole("button", { name: "Delete" });
  const iconWrap = primary.querySelector('[data-slot="dialog-primary-icon"]');
  expect(iconWrap?.getAttribute("aria-hidden")).toBe("true");
  expect(iconWrap?.querySelector("svg")).not.toBeNull();

  const cancel = within(dialog).getByRole("button", { name: "Cancel" });
  expect(cancel.querySelector("svg")).toBeNull();

  rerender(
    <DialogShell
      open
      onOpenChange={vi.fn()}
      title="Review warning"
      titleIcon={AlertTriangle}
      size="sm"
      primaryLabel="Continue"
      blockedReason={null}
      onSubmit={vi.fn()}
    />,
  );
  const headingWithIcon = screen.getByRole("heading", {
    name: "Review warning",
  });
  expect(
    headingWithIcon
      .querySelector('[data-slot="dialog-title-icon"]')
      ?.getAttribute("aria-hidden"),
  ).toBe("true");
});

test("explicit initialFocus focuses Cancel without scrolling past the heading", () => {
  const focus = vi.spyOn(HTMLElement.prototype, "focus");
  render(
    <DialogShell
      open
      onOpenChange={vi.fn()}
      title="Take ownership?"
      size="sm"
      primaryLabel="Take ownership"
      initialFocus="cancel"
      blockedReason={null}
      onSubmit={vi.fn()}
    />,
  );
  const cancel = screen.getByRole("button", { name: "Cancel" });
  expect(document.activeElement).toBe(cancel);
  expect(
    focus.mock.calls.some(
      ([options], index) =>
        focus.mock.contexts[index] === cancel &&
        options?.preventScroll === true,
    ),
  ).toBe(true);
  vi.restoreAllMocks();
});

test("a pending confirmation blocks repeated submits without needing a blocked reason", () => {
  const onSubmit = vi.fn();
  render(
    <DialogShell
      open
      onOpenChange={vi.fn()}
      title="Remove source?"
      size="sm"
      primaryLabel="Remove"
      primaryVariant="destructive"
      blockedReason={null}
      busy
      onSubmit={onSubmit}
    />,
  );

  fireEvent.click(screen.getByRole("button", { name: "Remove" }));
  expect(onSubmit).not.toHaveBeenCalled();
});
