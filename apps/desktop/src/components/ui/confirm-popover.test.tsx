// @vitest-environment jsdom
import { useRef, useState } from "react";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Trash2, Unlink } from "lucide-react";
import { afterEach, expect, test, vi } from "vitest";
import { ConfirmPopover } from "@/components/ui/confirm-popover";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import type { FailureDescription } from "@/lib/api/describe-failure";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function TriggerHarness({
  confirmVariant = "destructive",
  busy = false,
  error,
  onConfirm = vi.fn(),
}: {
  confirmVariant?: "destructive" | "default";
  busy?: boolean;
  error?: FailureDescription | null;
  onConfirm?: () => void;
}) {
  const [open, setOpen] = useState(false);
  return (
    <ConfirmPopover
      open={open}
      onOpenChange={setOpen}
      trigger={<button type="button">Remove link</button>}
      title="Remove the duplicate link?"
      description="T-KQ1 returns to the status it had before."
      icon={<Unlink />}
      confirmLabel="Remove duplicate link"
      confirmVariant={confirmVariant}
      busy={busy}
      {...(error !== undefined && { error })}
      onConfirm={onConfirm}
    />
  );
}

test("destructive ConfirmPopover announces alertdialog, focuses Cancel, and restores focus on Escape", async () => {
  const user = userEvent.setup();
  const onConfirm = vi.fn();
  const focus = vi.spyOn(HTMLElement.prototype, "focus");

  render(<TriggerHarness onConfirm={onConfirm} />);

  const trigger = screen.getByRole("button", { name: "Remove link" });
  await user.click(trigger);

  const dialog = await screen.findByRole("alertdialog", {
    name: "Remove the duplicate link?",
  });
  expect(dialog.textContent).toContain(
    "T-KQ1 returns to the status it had before.",
  );
  expect(dialog.getAttribute("aria-describedby")).toBeTruthy();

  const headerIcon = dialog.querySelector('[data-slot="confirm-popover-icon"]');
  expect(headerIcon?.getAttribute("aria-hidden")).toBe("true");
  expect(headerIcon?.querySelector("svg")).not.toBeNull();

  const cancel = within(dialog).getByRole("button", { name: "Cancel" });
  expect(cancel.querySelector("svg")).toBeNull();
  expect(cancel.getAttribute("data-variant")).toBe("ghost");

  const confirm = within(dialog).getByRole("button", {
    name: "Remove duplicate link",
  });
  expect(confirm.querySelector("svg")).not.toBeNull();

  await waitFor(() => expect(document.activeElement).toBe(cancel));
  expect(
    focus.mock.calls.some(
      ([options], index) =>
        focus.mock.contexts[index] === cancel &&
        options?.preventScroll === true,
    ),
  ).toBe(true);

  await user.keyboard("{Escape}");
  await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
  await waitFor(() => expect(document.activeElement).toBe(trigger));

  await user.click(trigger);
  await user.click(
    await screen.findByRole("button", { name: "Remove duplicate link" }),
  );
  expect(onConfirm).toHaveBeenCalledTimes(1);
});

test("non-destructive ConfirmPopover opens with initial focus on the confirm action", async () => {
  const user = userEvent.setup();
  render(<TriggerHarness confirmVariant="default" />);

  await user.click(screen.getByRole("button", { name: "Remove link" }));
  const dialog = await screen.findByRole("alertdialog", {
    name: "Remove the duplicate link?",
  });
  const confirm = within(dialog).getByRole("button", {
    name: "Remove duplicate link",
  });
  await waitFor(() => expect(document.activeElement).toBe(confirm));
});

test("shows a compact inline FailureAlert above the hairline and retries on confirm", async () => {
  const onConfirm = vi.fn();
  const failure: FailureDescription = {
    code: "workspace_locked",
    title: "Couldn't delete the update",
    sentence: "The workspace is busy.",
    details: "SQLITE_BUSY",
    action: "retry",
  };
  render(
    <ConfirmPopover
      open
      onOpenChange={vi.fn()}
      trigger={<button type="button">Delete</button>}
      title="Delete this update?"
      description="This can't be undone."
      icon={<Trash2 />}
      confirmLabel="Delete update"
      confirmVariant="destructive"
      error={failure}
      onConfirm={onConfirm}
    />,
  );

  const dialog = await screen.findByRole("alertdialog", {
    name: "Delete this update?",
  });
  const alert = within(dialog).getByRole("alert");
  expect(alert.textContent).toContain("Couldn't delete the update.");
  expect(alert.textContent).toContain("The workspace is busy.");

  const footer = dialog.querySelector('[data-slot="popover-footer"]');
  expect(footer?.getAttribute("data-variant")).toBe("actions");
  expect(
    Boolean(
      alert.compareDocumentPosition(footer!) & Node.DOCUMENT_POSITION_FOLLOWING,
    ),
  ).toBe(true);

  fireEvent.click(within(alert).getByRole("button", { name: "Retry" }));
  expect(onConfirm).toHaveBeenCalledTimes(1);
});

test("busy prevents Escape dismissal, disables Cancel, and stops repeated confirms", async () => {
  const user = userEvent.setup();
  const onOpenChange = vi.fn();
  const onConfirm = vi.fn();
  render(
    <ConfirmPopover
      open
      onOpenChange={onOpenChange}
      trigger={<button type="button">Delete</button>}
      title="Delete this update?"
      description="This can't be undone."
      icon={<Trash2 />}
      confirmLabel="Delete update"
      confirmVariant="destructive"
      busy
      onConfirm={onConfirm}
    />,
  );

  const dialog = await screen.findByRole("alertdialog", {
    name: "Delete this update?",
  });
  const cancel = within(dialog).getByRole("button", {
    name: "Cancel",
  }) as HTMLButtonElement;
  const confirm = within(dialog).getByRole("button", { name: "Delete update" });

  expect(cancel.disabled).toBe(true);
  expect(confirm.getAttribute("aria-busy")).toBe("true");
  expect(confirm.getAttribute("aria-disabled")).toBe("true");

  await user.keyboard("{Escape}");
  expect(onOpenChange).not.toHaveBeenCalled();

  fireEvent.click(confirm);
  expect(onConfirm).not.toHaveBeenCalled();
});

test("anchored mode opens from a DropdownMenu item, retains trigger visibility, and returns focus on Escape", async () => {
  const user = userEvent.setup();
  const onConfirm = vi.fn();

  function MenuAnchoredHarness() {
    const [open, setOpen] = useState(false);
    const [retained, setRetained] = useState(false);
    const requested = useRef(false);
    const trigger = useRef<HTMLButtonElement>(null);
    return (
      <span data-testid="actions-wrap" data-retained={retained || undefined}>
        <DropdownMenu>
          <ConfirmPopover
            open={open}
            onOpenChange={setOpen}
            anchor={
              <DropdownMenuTrigger asChild>
                <button ref={trigger} type="button">
                  Update actions
                </button>
              </DropdownMenuTrigger>
            }
            returnFocus={trigger}
            onOpenAutoFocus={() => setRetained(true)}
            onCloseAutoFocus={() => setRetained(false)}
            title="Delete this update?"
            description="Its details stay in Documents."
            icon={<Trash2 />}
            confirmLabel="Delete update"
            confirmVariant="destructive"
            onConfirm={onConfirm}
          />
          <DropdownMenuContent
            align="end"
            onCloseAutoFocus={(event) => {
              if (requested.current) {
                requested.current = false;
                event.preventDefault();
                setOpen(true);
              }
            }}
          >
            <DropdownMenuItem
              variant="destructive"
              onSelect={() => {
                requested.current = true;
              }}
            >
              Delete update
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </span>
    );
  }

  render(<MenuAnchoredHarness />);
  const trigger = screen.getByRole("button", { name: "Update actions" });
  trigger.focus();
  await user.keyboard("{Enter}");
  await user.click(
    await screen.findByRole("menuitem", { name: "Delete update" }),
  );

  const dialog = await screen.findByRole("alertdialog", {
    name: "Delete this update?",
  });
  expect(screen.getByTestId("actions-wrap").hasAttribute("data-retained")).toBe(
    true,
  );
  await waitFor(() =>
    expect(document.activeElement).toBe(
      within(dialog).getByRole("button", { name: "Cancel" }),
    ),
  );

  await user.keyboard("{Escape}");
  await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
  await waitFor(() => expect(document.activeElement).toBe(trigger));
  expect(screen.getByTestId("actions-wrap").hasAttribute("data-retained")).toBe(
    false,
  );
});
