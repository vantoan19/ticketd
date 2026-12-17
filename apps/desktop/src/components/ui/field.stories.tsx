import type { Meta, StoryObj } from "@storybook/react-vite";
import { useId, useRef, useState, type ComponentProps } from "react";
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

function ReportForm({
  variant = "default",
  disabled,
  readOnly,
}: ComponentProps<typeof Input>) {
  const title = useRef<HTMLInputElement>(null);
  const id = useId();
  const [result, setResult] = useState<string | null>(null);
  const invalid = result === "";
  return (
    <form
      className="w-80 max-w-full"
      noValidate
      onChange={() => setResult(null)}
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
          <FieldLabel htmlFor={id}>Report title</FieldLabel>
          <Input
            ref={title}
            id={id}
            variant={variant}
            required
            disabled={disabled}
            readOnly={readOnly}
            defaultValue={readOnly || disabled ? "Weekly review" : ""}
            aria-invalid={invalid}
            aria-describedby={id + "-hint"}
          />
          {invalid ? (
            <FieldError id={id + "-hint"}>Enter a report title.</FieldError>
          ) : (
            <FieldDescription id={id + "-hint"}>
              Use a short name for the report.
            </FieldDescription>
          )}
        </Field>
        <Field data-disabled={disabled}>
          <Label htmlFor={id + "-notes"}>Notes (optional)</Label>
          <Textarea
            id={id + "-notes"}
            disabled={disabled}
            readOnly={readOnly}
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
          "Pair a persistent label with Input for a title and Textarea for notes. Submit an empty title to focus the error, then correct it and press Enter. Tab moves between controls. A placeholder alone loses its context during editing. Use readOnly to allow copying locked text and disabled to skip a control. Reserve inline and title variants for in-place editing. [Field source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/field.tsx) · [Dialog example](./?path=/story/interaction-patterns-edit--recover)",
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
