import { Fragment, useState, type KeyboardEvent, type ReactNode } from "react";
import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
  CommandSeparator,
} from "@/components/ui/command";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Reference } from "@/components/ui/reference";
import "./picker-density.css";

/** One row of a ChoiceList. */
export type Choice = {
  value: string;
  /** The words; also what the search matches. */
  label: string;
  /** A 14px icon. Give every row of a list one, or none. */
  icon?: ReactNode;
  /** A mono reference before the label (T-FV10). */
  reference?: string;
  /** Trailing 12/16 muted meta or a Kbd, before the check. */
  meta?: ReactNode;
  disabled?: boolean;
  /** A generated choice that does not reserve its label as a name. */
  synthetic?: boolean;
  group?: string;
  /** Use when distinct groups can have the same heading. */
  groupId?: string;
  /** How many rows the heading says it holds. */
  groupCount?: number;
  /** Why a disabled row is unavailable; a 12/16 line under the label. */
  reason?: string;
};

/** A titled group of rows ("Linked to this ticket", "Recent"). */
export type ChoiceGroup = {
  id?: string;
  heading?: string;
  count?: number;
  choices: Choice[];
  separator?: boolean;
};

function groupChoices(choices: Choice[]): ChoiceGroup[] {
  const groups: ChoiceGroup[] = [];
  for (const choice of choices) {
    const previous = groups.at(-1);
    if (
      previous &&
      previous.heading === choice.group &&
      previous.id === choice.groupId
    ) {
      previous.choices.push(choice);
    } else {
      groups.push({
        ...(choice.group && { heading: choice.group, separator: true }),
        ...(choice.groupId && { id: choice.groupId }),
        ...(choice.groupCount !== undefined && { count: choice.groupCount }),
        choices: [choice],
      });
    }
  }
  return groups;
}

/**
 * The one choice-list anatomy (DESIGN.md section 11, P3) for every searchable
 * list in a popover or a dialog: an optional inset search row and 28px choices
 * (36px with `size="tall"` for ticket and record pickers) of [icon] [reference]
 * label · meta · trailing 14px check, a quiet "No matches" row, and an optional
 * "Create “x”" last row.
 *
 * - `selected`: the current value (single choice) or values (multi, such as
 *   tags). Current rows wear a trailing check and the list opens with the
 *   current single value highlighted, so Enter never clears it by accident.
 * - `clear`: the clearing choice ("No project"), drawn last after a separator.
 * - `onQueryChange`: the caller searches (an async picker) and passes the
 *   results in `groups`; without it the list filters its own rows by label.
 * - `unmatched`: a sentence for a search that found nothing while `clear` stays
 *   offered. Nothing is highlighted then, so Return does nothing until the
 *   person moves to the row.
 * - `rows`: a fixed list height in rows, so results never resize the overlay;
 *   otherwise the list grows up to 320px and then scrolls.
 *
 * Put it in a PopoverContent (a choice list) or a dialog body (a picker).
 */
export function ChoiceList({
  label,
  groups,
  selected,
  mixed,
  onSelect,
  clear,
  searchPlaceholder,
  query: controlledQuery,
  onQueryChange,
  create,
  canCreate,
  empty = "No matches",
  notice,
  size = "default",
  rows,
  autoFocus = true,
  wrapLabels = false,
  unmatched,
}: {
  unmatched?: ReactNode;
  /** Names the list for assistive technology ("Project choices"). */
  label: string;
  groups: ChoiceGroup[] | Choice[];
  selected?: string | readonly string[];
  /** Values that hold for only part of what is chosen for: a trailing dash. */
  mixed?: readonly string[];
  onSelect: (value: string) => void;
  clear?: Choice;
  /** Shows the search row: "Search {things} by title or reference". */
  searchPlaceholder?: string;
  query?: string;
  onQueryChange?: (query: string) => void;
  /** Offers "Create “x”" as the last row while the query matches no label. */
  create?: (query: string) => void;
  /** Suppress creation for a name that is unavailable outside the shown choices. */
  canCreate?: (query: string) => boolean;
  /** The empty row's words or a function of the query. Null hides the row. */
  empty?: ReactNode | ((query: string) => ReactNode);
  /** A row-sized line above the rows (a search failure, "Searching…"). */
  notice?: ReactNode;
  size?: "default" | "tall";
  rows?: number;
  autoFocus?: boolean;
  /** Keep technical identifiers, such as Git refs, visible on narrow panels. */
  wrapLabels?: boolean;
}) {
  const [ownQuery, setOwnQuery] = useState("");
  const query = controlledQuery ?? ownQuery;
  const sets: ChoiceGroup[] =
    groups.length > 0 && "choices" in (groups[0] as object)
      ? (groups as ChoiceGroup[])
      : groupChoices(groups as Choice[]);
  const chosen = (value: string) =>
    typeof selected === "string"
      ? selected === value
      : (selected?.includes(value) ?? false);
  const marks = selected !== undefined;
  const multi = selected !== undefined && typeof selected !== "string";
  // Whether the person has moved onto a row since the last search.
  const [armed, setArmed] = useState(false);
  const typed = query.trim();
  const needle = typed.toLowerCase();
  const localQuery = onQueryChange ? "" : needle;
  const exists = sets.some((set) =>
    set.choices.some(
      (choice) => !choice.synthetic && choice.label.toLowerCase() === needle,
    ),
  );
  const row = (choice: Choice) => (
    <CommandItem
      key={choice.value}
      value={choice.value || choice.label}
      size={size}
      disabled={choice.disabled ?? false}
      onSelect={() => onSelect(choice.value)}
      {...(marks && {
        "aria-checked": mixed?.includes(choice.value)
          ? ("mixed" as const)
          : chosen(choice.value),
      })}
    >
      {choice.icon}
      {choice.reference && <Reference>{choice.reference}</Reference>}
      <span className="flex min-w-0 flex-1 flex-col">
        <span className={wrapLabels ? "wrap-anywhere" : "truncate"}>
          {choice.label}
        </span>
        {choice.reason && (
          <span className="text-xs text-muted-foreground">{choice.reason}</span>
        )}
      </span>
      {choice.meta && (
        <span className="shrink-0 text-xs text-muted-foreground">
          {choice.meta}
        </span>
      )}
      {marks && (
        <span
          data-slot="choice-check"
          className={
            chosen(choice.value) || mixed?.includes(choice.value)
              ? undefined
              : "invisible"
          }
        >
          <DesktopIcon
            name={mixed?.includes(choice.value) ? "Minus" : "Check"}
            size={14}
          />
        </span>
      )}
    </CommandItem>
  );
  // Filter before drawing dividers so they follow the visible groups.
  const matches = (choice: Choice) =>
    !localQuery ||
    choice.label.toLowerCase().includes(localQuery) ||
    choice.reference?.toLowerCase().includes(localQuery);
  const visibleSets = sets
    .map((set) => ({ ...set, choices: set.choices.filter(matches) }))
    .filter((set) => set.choices.length > 0);
  const current = typeof selected === "string" ? selected : undefined;
  const nothing = Boolean(unmatched) && visibleSets.length === 0;
  const holdReturn = (event: KeyboardEvent) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") setArmed(true);
    else if (event.key === "Enter" && !armed) {
      event.preventDefault();
      event.stopPropagation();
    }
  };
  return (
    <Command
      label={label}
      data-choice-size={size}
      shouldFilter={false}
      {...(nothing && {
        "data-unarmed": armed ? undefined : "",
        onKeyDownCapture: holdReturn,
        onPointerMove: () => setArmed(true),
      })}
      {...(current !== undefined && {
        defaultValue: current || clear?.label || "",
      })}
    >
      {searchPlaceholder && (
        <CommandInput
          aria-label={searchPlaceholder}
          placeholder={searchPlaceholder}
          autoFocus={autoFocus}
          value={query}
          onValueChange={(next) => {
            setOwnQuery(next);
            setArmed(false);
            onQueryChange?.(next);
          }}
        />
      )}
      <CommandList
        aria-multiselectable={multi || undefined}
        {...(rows && {
          style: {
            height: `calc(${rows} * var(--choice-row-height, ${size === "tall" ? "var(--choice-tall-height)" : "var(--control-height)"}) + 8px)`,
          },
        })}
      >
        {notice && (
          <div className="flex min-h-8 items-center px-2 text-xs text-muted-foreground">
            {notice}
          </div>
        )}
        {nothing && (
          <p className="pick-none" role="status">
            {unmatched}
          </p>
        )}
        {empty !== null && !nothing && (
          <CommandEmpty>
            {typeof empty === "function" ? empty(typed) : empty}
          </CommandEmpty>
        )}
        {visibleSets.map((set, index) => (
          <Fragment key={set.id ?? set.heading ?? index}>
            {(set.separator ?? Boolean(set.heading)) && index > 0 && (
              <CommandSeparator alwaysRender />
            )}
            <CommandGroup
              {...(set.heading && {
                heading:
                  set.count === undefined ? (
                    set.heading
                  ) : (
                    <>
                      {set.heading}{" "}
                      <span className="pick-count">{set.count}</span>
                    </>
                  ),
              })}
              {...(set.id && { value: set.id })}
            >
              {set.choices.map(row)}
            </CommandGroup>
          </Fragment>
        ))}
        {create && typed && !exists && (canCreate?.(typed) ?? true) && (
          <CommandGroup forceMount>
            <CommandItem
              forceMount
              value={`create:${typed}`}
              size={size}
              onSelect={() => create(typed)}
            >
              <DesktopIcon name="Plus" size={14} />
              <span className="min-w-0 flex-1 truncate">Create “{typed}”</span>
            </CommandItem>
          </CommandGroup>
        )}
        {clear && matches(clear) && (
          <>
            {visibleSets.length > 0 && <CommandSeparator alwaysRender />}
            <CommandGroup>{row(clear)}</CommandGroup>
          </>
        )}
      </CommandList>
    </Command>
  );
}
