/** What a Send does with edits by hand that are not saved yet, said on its button. */
import type { DesignRequest } from "@/lib/api/design-requests";

export function savesFirst(changes: number, requests: DesignRequest[]) {
  // While an Agent works the edits stay in the draft and go on top of its version.
  const working = requests.some(
    (request) =>
      request.state === "working" ||
      request.state === "unconfirmed" ||
      (request.state === "waiting" && !request.paused),
  );
  if (!changes || working) return undefined;
  return changes === 1
    ? "Saves your change first"
    : `Saves your ${changes} changes first`;
}
