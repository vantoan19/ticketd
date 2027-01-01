import { useMemo } from "react";
import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";

const empty: ReadonlyMap<string, string> = new Map();

/** Compact rows carry only the type reference. Read its description once per view. */
export function useTicketTypeDescriptions(active: boolean) {
  const types = useWorkflowSetup(active).value?.ticket_types;
  return useMemo(
    () =>
      active && types
        ? new Map(types.map(({ id, about }) => [id, about]))
        : empty,
    [active, types],
  );
}
