import { useReads } from "./reads-context";

/**
 * How many changes of the Workspace this app has seen, asked when it is needed: code
 * that only compares it, before and after a read, is not drawn again for each change.
 */
export function useChangesSeen(): () => number {
  return useReads("useChangesSeen").changes;
}
