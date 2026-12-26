import { useState } from "react";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWrote } from "@/lib/workspace-reads";

/** A change that adds no version, then the reads that show it. */
export function useArtifactWrite(action = "save this change") {
  const wrote = useWrote();
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [last, setLast] = useState<() => Promise<unknown>>();
  async function write(change: () => Promise<unknown>): Promise<boolean> {
    setLast(() => change);
    setFailure(null);
    try {
      await change();
      await wrote();
      return true;
    } catch (reason) {
      setFailure(describeFailure(reason, action));
      return false;
    }
  }
  /** Run the change that failed once more. */
  const retry = () => (last ? write(last) : Promise.resolve(false));
  return { write, failure, retry };
}
