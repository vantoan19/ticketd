import type { Ticket } from "@/lib/api/client";

type PlaceCheck = NonNullable<NonNullable<Ticket["place"]>["check"]>;

export const CHANGED_AFTER_CHECK = "Changed after this check";

export function outdatedLine({ newer_by, newer_revision }: PlaceCheck): string {
  if (!newer_revision) return "Something newer was linked after this check";
  return newer_by
    ? `${newer_by} changed the fix after this check: ${newer_revision}`
    : `The fix changed after this check: ${newer_revision}`;
}
