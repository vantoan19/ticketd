import { useId, useState } from "react";
import { Button } from "@/components/ui/button";
import {
  Popover,
  PopoverBody,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Field, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import type { FieldInput, ProjectField } from "@/lib/api/client";
import { DraftPropertyPicker } from "./DraftPropertyPicker";
import { FIELD_ICONS } from "./field-look";
import { parseNumber } from "./fields-editor";
import { withScheme } from "./fields";
import { TagChoiceIcon } from "./TagChoiceIcon";

export function fieldInputsForSubmit(
  fields: Record<string, FieldInput>,
  definitions: ReadonlyMap<string, ProjectField>,
): Record<string, FieldInput> {
  return Object.fromEntries(
    Object.entries(fields).map(([id, value]) => {
      if (typeof value !== "string") return [id, value];
      switch (definitions.get(id)?.type) {
        case "number":
          return [id, parseNumber(value)];
        case "link":
          return [id, withScheme(value.trim()) || null];
        default:
          return [id, value];
      }
    }),
  );
}

export function DraftFieldControl({
  field,
  value,
  onChange,
  disabled,
}: {
  field: ProjectField;
  value: FieldInput | undefined;
  onChange: (value: FieldInput) => void;
  disabled: boolean;
}) {
  const icon = <DesktopIcon name={FIELD_ICONS[field.type]} size={14} />;
  const empty = {
    value: "",
    label: "Empty",
    icon: <DesktopIcon name="X" size={14} />,
    synthetic: true,
  };
  if (field.type === "checkbox") {
    const selected = value === true ? "yes" : value === false ? "no" : "";
    return (
      <DraftPropertyPicker
        label={field.name}
        display={
          selected === "yes" ? "Yes" : selected === "no" ? "No" : "Empty"
        }
        icon={icon}
        selected={selected}
        options={[
          { value: "yes", label: "Yes" },
          { value: "no", label: "No" },
          empty,
        ]}
        onSelect={(next) => onChange(next ? next === "yes" : null)}
        disabled={disabled}
      />
    );
  }
  if (field.type === "single" || field.type === "multiple") {
    const multiple = field.type === "multiple";
    const items = Array.isArray(value)
      ? value
      : typeof value === "string"
        ? [value]
        : [];
    return (
      <DraftPropertyPicker
        label={field.name}
        display={
          items
            .map(
              (id) =>
                field.options.find((option) => option.id === id)?.name ??
                "Deleted",
            )
            .join(", ") || field.name
        }
        icon={icon}
        selected={multiple ? items : (items[0] ?? "")}
        options={[
          ...field.options.map(({ id, name, color }) => ({
            value: id,
            label: name,
            icon: <TagChoiceIcon color={color} size="picker" />,
          })),
          ...(!multiple ? [empty] : []),
        ]}
        onSelect={(id) => {
          if (!multiple) {
            onChange(id || null);
            return;
          }
          const next = items.includes(id)
            ? items.filter((item) => item !== id)
            : [...items, id];
          onChange(next.length ? next : null);
        }}
        disabled={disabled}
      />
    );
  }
  return (
    <TextDraftField
      field={field}
      value={value}
      disabled={disabled}
      onChange={onChange}
    />
  );
}

function TextDraftField({
  field,
  value,
  disabled,
  onChange,
}: {
  field: ProjectField;
  value: FieldInput | undefined;
  disabled: boolean;
  onChange: (value: FieldInput) => void;
}) {
  const id = useId();
  const [open, setOpen] = useState(false);
  const shown =
    typeof value === "string" || typeof value === "number" ? String(value) : "";
  return (
    <Popover open={open && !disabled} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button
          type="button"
          variant="property"
          size="compact"
          disabled={disabled}
          aria-label={`${field.name}: ${shown || "Empty"}`}
        >
          <DesktopIcon name={FIELD_ICONS[field.type]} size={14} />
          <span className="min-w-0 truncate">{shown || field.name}</span>
        </Button>
      </PopoverTrigger>
      <PopoverContent align="start" aria-label={field.name}>
        <PopoverBody>
          <Field>
            <FieldLabel htmlFor={id}>{field.name}</FieldLabel>
            <Input
              id={id}
              disabled={disabled}
              type={field.type === "date" ? "date" : "text"}
              inputMode={
                field.type === "number"
                  ? "decimal"
                  : field.type === "link"
                    ? "url"
                    : undefined
              }
              value={shown}
              onChange={(event) => onChange(event.currentTarget.value || null)}
              onKeyDown={(event) => {
                if (
                  event.key === "Enter" &&
                  !event.nativeEvent.isComposing &&
                  !event.metaKey &&
                  !event.ctrlKey
                ) {
                  event.preventDefault();
                  setOpen(false);
                }
              }}
            />
          </Field>
        </PopoverBody>
      </PopoverContent>
    </Popover>
  );
}
