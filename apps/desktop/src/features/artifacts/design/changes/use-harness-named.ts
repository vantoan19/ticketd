import { useHarnessCatalog } from "@/features/chats/harness-catalog";

/** A save names its maker by the harness's name or, from the CLI, by its id. */
export function useHarnessNamed(by: string | null | undefined) {
  const wanted = by?.toLowerCase();
  return useHarnessCatalog().find(
    (each) => each.name.toLowerCase() === wanted || each.id === wanted,
  );
}
