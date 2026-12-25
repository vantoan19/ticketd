import { useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { ChoiceList } from "@/components/ui/choice-list";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";

/**
 * Chooses several tags (DESIGN.md section 11, P3): a field that shows the
 * chosen tags as badges and opens a ChoiceList below it. Rows toggle with a
 * trailing check and the list stays open; typing filters, and a new word is
 * offered as "Create “x”" (matching ignores case, so no duplicate by case).
 * `size="field"` uses a 40px minimum for dialogs; `sm` uses 28px for toolbars.
 */
export function TagPicker({
  label,
  values,
  onChange,
  suggestions = [],
  placeholder = "Add tags",
  size = "field",
  disabled = false,
}: {
  /** The accessible name of the control ("Tags"). */
  label: string;
  values: readonly string[];
  onChange: (values: string[]) => void;
  /** Existing tags to offer; chosen ones are listed too. */
  suggestions?: readonly string[];
  placeholder?: string;
  size?: "field" | "sm";
  disabled?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const has = (tag: string) =>
    values.some((value) => value.toLowerCase() === tag.toLowerCase());
  const toggle = (tag: string) =>
    onChange(
      has(tag)
        ? values.filter((value) => value.toLowerCase() !== tag.toLowerCase())
        : [...values, tag],
    );
  // Keep suggestions in place while using the spelling of any selected tag.
  const offered = new Map(
    [...suggestions, ...values].map((tag) => [tag.toLowerCase(), tag]),
  );
  const needle = query.trim().toLowerCase();
  const visible = [...offered]
    .filter(([key]) => key.includes(needle))
    .map(([, tag]) => tag);
  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (!next) setQuery("");
      }}
    >
      <PopoverTrigger asChild>
        <Button
          type="button"
          variant="outline"
          size="compact-wrap"
          className={size === "field" ? "min-h-10" : undefined}
          disabled={disabled}
          aria-label={`${label}: ${values.length ? values.join(", ") : placeholder}`}
        >
          <span className="flex min-w-0 flex-1 flex-wrap items-center gap-1">
            {values.length ? (
              values.map((tag) => (
                <Badge key={tag} variant="tag" className="max-w-full">
                  <span className="truncate">{tag}</span>
                </Badge>
              ))
            ) : (
              <span className="text-muted-foreground">{placeholder}</span>
            )}
          </span>
          <DesktopIcon name="ChevronDown" size={14} />
        </Button>
      </PopoverTrigger>
      <PopoverContent
        align="start"
        variant="list"
        aria-label={`${label} choices`}
      >
        <ChoiceList
          label={`${label} choices`}
          searchPlaceholder="Search tags"
          query={query}
          onQueryChange={setQuery}
          groups={visible.map((tag) => ({
            value: tag,
            label: tag,
            icon: <DesktopIcon name="Tag" size={14} />,
          }))}
          selected={values}
          onSelect={toggle}
          create={(tag) => {
            if (!has(tag)) onChange([...values, tag]);
            setQuery("");
          }}
          empty={(typed) => (typed ? "No matching tags" : "No tags yet")}
        />
      </PopoverContent>
    </Popover>
  );
}
