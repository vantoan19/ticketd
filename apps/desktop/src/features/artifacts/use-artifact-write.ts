import { useState } from "react";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWrote } from "@/lib/workspace-reads";

/** A change that adds no version, then the reads that show it. */
export function useArtifactWrite() {
  const wrote = useWrote();
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  async function write(change: () => Promise<unknown>) {
    setFailure(null);
    try {
      await change();
      await wrote();
      return true;
    } catch (reason) {
      setFailure(describeFailure(reason, "save this change"));
      return false;
    }
  }
  return { write, failure };
}
