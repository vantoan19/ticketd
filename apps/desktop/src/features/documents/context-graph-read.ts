import { client } from "@/lib/api/client";
import { read } from "@/lib/workspace-reads";

export type ContextGraphReadArgs = {
  center: string;
  includeDetails: boolean;
  expandedIds: readonly string[];
  pages: readonly { anchor: string; group: number; offset: number }[];
};

/** Shared read of an expanded Context Graph centered on a record. */
export const contextGraphRead = read({
  key: "context-graph",
  call: ({
    center,
    includeDetails,
    expandedIds,
    pages,
  }: ContextGraphReadArgs) =>
    client.contextGraphExpanded(
      center,
      includeDetails,
      [...expandedIds],
      [...pages],
    ),
  failure: "load the graph",
});
