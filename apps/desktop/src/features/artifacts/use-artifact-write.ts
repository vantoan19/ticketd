import { useState } from "react";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { artifacts, type ArtifactView } from "@/lib/api/artifacts";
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

/** Retry on an incomplete version: fetch the Files this computer is missing. */
export function useFetchMissing() {
  const { write, failure, retry } = useArtifactWrite("get the missing Files");
  const [retrying, setRetrying] = useState(false);
  async function track(run: Promise<boolean>) {
    setRetrying(true);
    const got = await run;
    setRetrying(false);
    return got;
  }
  return {
    retrying,
    failure,
    /** Whether every File arrived. */
    fetch: (view: ArtifactView) =>
      track(write(() => artifacts.download(view.id, view.version_id))),
    again: () => void track(retry()),
  };
}
