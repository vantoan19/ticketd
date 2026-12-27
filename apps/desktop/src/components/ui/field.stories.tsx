import type { Meta, StoryObj } from "@storybook/react-vite";
import { useRef, useState, type ComponentProps } from "react";
import { Button } from "./button";
import {
  Field,
  FieldDescription,
  FieldError,
  FieldGroup,
  FieldLabel,
} from "./field";
import { Input } from "./input";
import { Label } from "./label";
import { Textarea } from "./textarea";
import { useFieldAssociation } from "./use-field-association";

function ReportForm({
  variant = "default",
  disabled,
  readOnly,
}: ComponentProps<typeof Input>) {
  const title = useRef<HTMLInputElement>(null);
  const notesField = useFieldAssociation();
  const [result, setResult] = useState<string | null>(null);
  const invalid = result === "";
  const titleField = useFieldAssociation({ description: true, invalid });
  return (
    <form
      className="w-80 max-w-full"
      noValidate
      onSubmit={(event) => {
        event.preventDefault();
        if (disabled || readOnly) return;
        if (!title.current?.value.trim()) {
          setResult("");
          title.current?.focus();
          return;
        }
        setResult(title.current.value.trim());
      }}
    >
      <FieldGroup>
        <Field data-invalid={invalid} data-disabled={disabled}>
          <FieldLabel {...titleField.label}>Report title</FieldLabel>
          <Input
            ref={title}
            {...titleField.control}
            variant={variant}
            required
            disabled={disabled}
            readOnly={readOnly}
            defaultValue={readOnly || disabled ? "Weekly review" : ""}
            onChange={() => setResult(null)}
          />
          {invalid && (
            <FieldError {...titleField.error}>
              Enter a report title so readers can distinguish it from other
              reports about the same work.
            </FieldError>
          )}
          <FieldDescription {...titleField.description}>
            Use a short name for the report.
          </FieldDescription>
        </Field>
        <Field data-disabled={disabled}>
          <Label {...notesField.label}>Notes (optional)</Label>
          <Textarea
            {...notesField.control}
            disabled={disabled}
            readOnly={readOnly}
            onChange={() => {
              if (result) setResult(null);
            }}
          />
        </Field>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="wrap-anywhere" role="status">
            {result && "Saved " + result}
          </span>
          <Button type="submit" size="sm" disabled={disabled || readOnly}>
            Save report
          </Button>
        </div>
      </FieldGroup>
    </form>
  );
}

const meta = {
  title: "Components/Fields and validation",
  component: Input,
  subcomponents: {
    Field,
    FieldLabel,
    Label,
    FieldDescription,
    FieldError,
    Textarea,
  },
  tags: ["autodocs"],
  render: (args) => <ReportForm {...args} />,
  parameters: {
    controls: { include: ["variant", "disabled", "readOnly"] },
    docs: {
      description: {
        component:
          "Pair a persistent label with Input for a title and Textarea for notes. Submit an empty title, Tab to Notes, then return to the title to find its error and hint. Correct the title to clear its error while keeping the hint. Use readOnly to allow copying locked text and disabled to skip a control. Reserve inline and title variants for in-place editing. [Field source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/field.tsx) · [Dialog example](./?path=/story/interaction-patterns-edit--recover)",
      },
    },
  },
  args: { variant: "default", disabled: false, readOnly: false },
  argTypes: {
    variant: {
      control: "select",
      options: [
        "default",
        "inline",
        "title",
        "document-title",
        "capture-title",
      ],
    },
  },
} satisfies Meta<typeof Input>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Validation: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-input",
    "intent-textarea",
    "intent-label",
    "intent-required-field",
    "intent-validate-form",
  ],
};
export const ReadOnly: Story = { args: { readOnly: true } };
export const Disabled: Story = { args: { disabled: true } };
