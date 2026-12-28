import type { DesktopIconName } from "@/components/ui/desktop-icon";
import type { FieldOption, FieldType } from "@/lib/api/client";
import type { TicketTagDisplay } from "./ticket-tag-display";

export const FIELD_ICONS: Record<FieldType, DesktopIconName> = {
  text: "Type",
  number: "Hash",
  date: "Calendar",
  link: "Link2",
  checkbox: "SquareCheck",
  single: "CircleDot",
  multiple: "ListChecks",
  agent: "Bot",
};

/** An option as the tag chip draws it. It is no tag: it has no group or icon. */
export const optionPill = (option: FieldOption): TicketTagDisplay => ({
  name: option.name,
  color: option.color,
  icon: null,
  look: "tint",
  description: null,
  group: null,
  primary: false,
});
