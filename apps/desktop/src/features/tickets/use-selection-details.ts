import { useEffect, useState } from "react";
import { client, type BrowseTicket } from "@/lib/api/client";

type Detail = Pick<
  BrowseTicket,
  | "reference"
  | "status"
  | "project_status"
  | "project_id"
  | "plan_id"
  | "tags"
  | "source"
>;

/**
 * What each selected ticket has now, by reference: the listed copy at once,
 * and a read of any selected ticket the list does not hold (another page, or
 * filtered out), so a count such as "2 of 3" covers the whole selection.
 */
export function useSelectionDetails(
  selection: string[],
  listed: BrowseTicket[],
) {
  const [read, setRead] = useState<Record<string, Detail>>({});
  const known = new Map(listed.map((ticket) => [ticket.reference, ticket]));
  const missing = selection.filter((reference) => !known.has(reference));
  const missingKey = missing.join(",");
  useEffect(() => {
    let active = true;
    const wanted = missingKey ? missingKey.split(",") : [];
    void Promise.all(
      wanted.map((reference) =>
        client.showTicket(reference).then(
          (ticket) => [reference, ticket] as const,
          () => null,
        ),
      ),
    ).then((found) => {
      if (!active) return;
      setRead(
        Object.fromEntries(found.flatMap((entry) => (entry ? [entry] : []))),
      );
    });
    return () => {
      active = false;
    };
  }, [missingKey]);
  return selection.flatMap((reference) => {
    const ticket = known.get(reference) ?? read[reference];
    return ticket ? [ticket] : [];
  });
}
