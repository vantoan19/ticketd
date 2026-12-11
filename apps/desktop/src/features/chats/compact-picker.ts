import { useCallback, useSyncExternalStore } from "react";

const narrow = "(max-width: 360px) and (max-height: 500px)";
const shortCoarse =
  "(max-width: 480px) and (max-height: 400px) and (pointer: coarse)";

export function useCompactChatPicker(
  picker: "harness" | "worktree" = "worktree",
) {
  const query = picker === "harness" ? `${narrow}, ${shortCoarse}` : narrow;
  const subscribe = useCallback(
    (onChange: () => void) => {
      const media = window.matchMedia(query);
      media.addEventListener("change", onChange);
      return () => media.removeEventListener("change", onChange);
    },
    [query],
  );
  return useSyncExternalStore(
    subscribe,
    () => window.matchMedia(query).matches,
    () => false,
  );
}
