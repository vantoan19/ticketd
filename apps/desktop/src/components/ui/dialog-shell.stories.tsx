import { useExampleDialog } from "../../../../design-system/use-example-dialog";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState, useId } from "react";
import { Trash2 } from "lucide-react";
import { Button } from "./button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
  DialogTrigger,
} from "./dialog";
import { DialogShell } from "./dialog-shell";
import { FieldError } from "./field";
import { Label } from "./label";
import { Input } from "./input";

function ReviewDialog({ size }: { size: "sm" | "md" | "lg" }) {
  const id = useId();
  const errorId = useId();
  const { dialog, show, close } = useExampleDialog();
  const [name, setName] = useState("Release notes");
  const [draft, setDraft] = useState(name);
  const [removed, setRemoved] = useState(false);
  const remove = size === "sm";
  const invalid = !remove && !draft.trim();
  return (
    <div className="grid justify-items-center gap-2">
      <span role="status">{removed ? "Moved to Trash" : name}</span>
      {removed ? (
        <Button size="sm" variant="outline" onClick={() => setRemoved(false)}>
          Restore draft
        </Button>
      ) : (
        <Button size="sm" variant="outline" onClick={show}>
          {remove
            ? "Delete draft"
            : size === "lg"
              ? "Review draft"
              : "Rename draft"}
        </Button>
      )}
      <DialogShell
        size={size}
        {...dialog}
        title={
          remove
            ? "Move draft to Trash?"
            : size === "lg"
              ? "Review draft"
              : "Rename draft"
        }
        description={
          remove
            ? "You can restore it from Trash."
            : "Only this sample will change."
        }
        primaryLabel={remove ? "Move to Trash" : "Save changes"}
        primaryVariant={remove ? "destructive" : "default"}
        primaryIcon={remove ? <Trash2 /> : null}
        blockedReason={invalid ? "Add a title to save." : null}
        onCancel={() => close(() => setDraft(name))}
        onSubmit={() =>
          close(() => {
            if (remove) setRemoved(true);
            else {
              setName(draft.trim());
              setDraft(draft.trim());
            }
          })
        }
      >
        {remove ? (
          name
        ) : (
          <div className="grid gap-2">
            {size === "lg" && <p>Current title · {name}</p>}
            <Label htmlFor={id}>Draft title</Label>
            <Input
              id={id}
              aria-invalid={invalid}
              aria-describedby={invalid ? errorId : undefined}
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
            />
            {invalid && (
              <FieldError id={errorId}>Enter a draft title.</FieldError>
            )}
          </div>
        )}
      </DialogShell>
    </div>
  );
}

const meta = {
  title: "Components/Overlays/DialogShell",
  component: ReviewDialog,
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component: [
          "Choose a small confirmation, a medium form or a large review. Pair a clear title with one primary action and a text-only dismissal.",
          "When a retry replaces a destructive preview, pass a cancelRef and focus Cancel after the new review renders. A second Enter should dismiss the review safely.",
          "Tab stays inside. A destructive confirmation focuses Cancel. Escape restores the opener. Replace the body for another step instead of stacking dialogs. Reserve [DialogContent](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/dialog.tsx) for a viewer without a commit action.",
          "[DialogShell source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/dialog-shell.tsx) · [Production example](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/sync/UseAnotherAccountDialog.tsx)",
        ].join("\n\n"),
      },
    },
  },
  args: { size: "sm" },
  argTypes: { size: { control: "inline-radio", options: ["sm", "md", "lg"] } },
} satisfies Meta<typeof ReviewDialog>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Confirmation: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-dialog-shell",
    "intent-dialog",
    "intent-safe-initial-focus",
    "intent-modal-confirmation",
  ],
};
export const Form: Story = { args: { size: "md" } };
export const Review: Story = { args: { size: "lg" } };

/** Use a viewer for a read-only preview. Close with Escape or the named close control. */
export const Viewer: Story = {
  parameters: { controls: { disable: true } },
  render: () => (
    <Dialog>
      <DialogTrigger asChild>
        <Button size="sm" variant="outline">
          Preview notes
        </Button>
      </DialogTrigger>
      <DialogContent size="viewer">
        <div className="grid gap-2 p-6">
          <DialogTitle>Release notes</DialogTitle>
          <DialogDescription>Draft for the next release</DialogDescription>
          <p>Keyboard navigation now returns to the last selected row.</p>
        </div>
      </DialogContent>
    </Dialog>
  ),
};
