import { useState } from "react";

/** Whether `shown` has been true yet: what it guards mounts on the first use and stays. */
export function useVisited(shown: boolean): boolean {
  const [visited, setVisited] = useState(shown);
  if (shown && !visited) setVisited(true);
  return visited || shown;
}
