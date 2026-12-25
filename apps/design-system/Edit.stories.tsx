import { useExampleDialog } from "./use-example-dialog";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useId, useState } from "react";
import { Button } from "@/components/ui/button";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  Field,
  FieldError,
  FieldGroup,
  FieldLabel,
} from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Picker } from "@/components/ui/picker";
import { Switch } from "@/components/ui/switch";
import { describeFailure } from "@/lib/api/describe-failure";

const initialReport = {
  title: "Weekly review",
  grouping: "Status",
  dates: false,
  totals: false,
};
const saveFailure = describeFailure(
  { code: "unavailable", message: "Synthetic report store timed out" },
  "save the report",
);

function EditReport() {
  const [saved, setSaved] = useState(initialReport);
  const [draft, setDraft] = useState(saved);
  const { dialog, show, close } = useExampleDialog();
  const [failedAttempts, setFailedAttempts] = useState(0);
  const titleId = useId();
  const errorId = useId();
  const invalid = !draft.title.trim();

  function save() {
    if (invalid) return;
    if (failedAttempts < 2) {
      setFailedAttempts(failedAttempts + 1);
      return;
    }
    close(() => {
      setSaved(draft);
      setFailedAttempts(0);
    });
  }

  return (
    <section className="flex max-w-md flex-col items-start gap-4">
      <div className="flex flex-col gap-1">
        <h1 className="font-semibold">Recover a failed edit</h1>
        <p className="text-muted-foreground">
          Edit the sample report. The first save and first retry fail. Open
          Details, then retry again to save the same draft.
        </p>
      </div>
      <div role="status">
        <h2 className="font-medium">{saved.title}</h2>
        <p className="text-muted-foreground">
          Grouped by {saved.grouping.toLowerCase()}
          {saved.dates && " · Dates"}
          {saved.totals && " · Totals"}
        </p>
      </div>
      <Button onClick={show}>Edit report</Button>
      <DialogShell
        title="Edit report"
        {...dialog}
        onCancel={() =>
          close(() => {
            setDraft(saved);
            setFailedAttempts(0);
          })
        }
        primaryLabel="Save changes"
        blockedReason={invalid ? "Enter a report title to save." : null}
        onSubmit={save}
        error={
          failedAttempts > 0 && (
            <FailureAlert
              size="compact"
              failure={{
                ...saveFailure,
                sentence: `${saveFailure.sentence} Your edits are still here.`,
              }}
              {...(!invalid && { onRetry: save })}
            />
          )
        }
      >
        <FieldGroup>
          <Field>
            <FieldLabel htmlFor={titleId}>Report title</FieldLabel>
            <Input
              id={titleId}
              value={draft.title}
              aria-invalid={invalid}
              aria-describedby={invalid ? errorId : undefined}
              onChange={(event) =>
                setDraft({ ...draft, title: event.target.value })
              }
            />
            {invalid && (
              <FieldError id={errorId}>A title is required.</FieldError>
            )}
          </Field>
          <Picker
            stacked
            label="Group by"
            value={draft.grouping}
            options={[
              { value: "Status", label: "Status" },
              { value: "Project", label: "Project" },
            ]}
            onValueChange={(grouping) => setDraft({ ...draft, grouping })}
          />
          <FieldLabel>
            <Switch
              checked={draft.dates}
              onCheckedChange={(dates) => setDraft({ ...draft, dates })}
            />
            Include dates
          </FieldLabel>
          <FieldLabel>
            <Switch
              checked={draft.totals}
              onCheckedChange={(totals) => setDraft({ ...draft, totals })}
            />
            Include totals
          </FieldLabel>
        </FieldGroup>
      </DialogShell>
    </section>
  );
}

const meta = {
  title: "Interaction Patterns/Edit",
  component: EditReport,
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Escape keeps your draft. Cancel discards it. On each failure, keep the dialog and draft in place and put diagnostics behind Details. On success, return focus to the opener and announce the saved report once. [Dialog and picker guidance](https://github.com/vantoan19/ticketd/blob/main/docs/design/components.md#menus-selects-popovers-and-pickers)",
      },
    },
  },
} satisfies Meta<typeof EditReport>;

export default meta;

export const Recover: StoryObj<typeof meta> = {
  tags: ["canonical", "manifest", "intent-recover-failed-edit"],
};
