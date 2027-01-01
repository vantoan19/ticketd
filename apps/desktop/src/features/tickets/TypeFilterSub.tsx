import { Fragment, type ComponentProps, type ReactNode } from "react";
import { Shapes, X } from "@/lib/icons";
import {
  DropdownMenuCheckboxItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
} from "@/components/ui/dropdown-menu";
import type { TicketTypeFilter } from "@/lib/api/client";
import type { TicketTypeRef } from "@/lib/api/ticket-type-ref";
import { ticketTypeChoices } from "./ticket-type-choices";

export function TypeFilterSub({
  types,
  filter,
  onChange,
  sub,
  meta,
  onFocusOutside,
}: {
  types: readonly TicketTypeRef[] | undefined;
  filter: TicketTypeFilter | undefined;
  onChange: (filter: TicketTypeFilter | undefined) => void;
  sub: ComponentProps<typeof DropdownMenuSub>;
  meta: ReactNode;
  onFocusOutside: ComponentProps<
    typeof DropdownMenuSubContent
  >["onFocusOutside"];
}) {
  const selected = filter?.ids ?? [];
  const includeEmpty = filter?.include_empty ?? false;
  const liveIds =
    types && selected.filter((id) => types.some((type) => type.id === id));
  function apply(ids: string[], include_empty: boolean) {
    onChange(ids.length || include_empty ? { ids, include_empty } : undefined);
  }
  return (
    <DropdownMenuSub {...sub}>
      <DropdownMenuSubTrigger>
        <Shapes aria-hidden="true" />
        Type
        {meta}
      </DropdownMenuSubTrigger>
      <DropdownMenuSubContent
        aria-label="Type"
        className="max-h-80"
        onFocusOutside={onFocusOutside}
      >
        {ticketTypeChoices(types ?? []).map((choice) => (
          <Fragment key={choice.value}>
            {!choice.value && !!types?.length && <DropdownMenuSeparator />}
            <DropdownMenuCheckboxItem
              checked={
                choice.value ? selected.includes(choice.value) : includeEmpty
              }
              onCheckedChange={(checked) => {
                if (!choice.value) apply(selected, checked);
                else {
                  apply(
                    checked
                      ? [...selected, choice.value]
                      : selected.filter((id) => id !== choice.value),
                    includeEmpty,
                  );
                }
              }}
            >
              {choice.icon}
              <span className="truncate">{choice.label}</span>
            </DropdownMenuCheckboxItem>
          </Fragment>
        ))}
        {liveIds && liveIds.length < selected.length && (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuCheckboxItem
              checked
              onCheckedChange={() => apply(liveIds, includeEmpty)}
            >
              <X aria-hidden="true" />
              Deleted
            </DropdownMenuCheckboxItem>
          </>
        )}
      </DropdownMenuSubContent>
    </DropdownMenuSub>
  );
}
