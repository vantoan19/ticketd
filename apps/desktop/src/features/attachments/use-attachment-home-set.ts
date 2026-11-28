import { useEffect, useState } from "react";
import { attachments, type AttachmentBrowseRow } from "@/lib/api/attachments";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWorkspaceChange } from "@/lib/workspace-change";

export function useAttachmentHomeSet(anchor: string | null, refresh: number) {
  const revision = useWorkspaceChange();
  const [result, setResult] = useState<{
    anchor: string;
    rows: AttachmentBrowseRow[];
    failure: FailureDescription | null;
  } | null>(null);

  useEffect(() => {
    if (!anchor) return;
    let current = true;
    void attachments.homeSet(anchor).then(
      (rows) => {
        if (current) setResult({ anchor, rows, failure: null });
      },
      (reason: unknown) => {
        if (current)
          setResult((previous) => ({
            anchor,
            rows: previous?.anchor === anchor ? previous.rows : [],
            failure: describeFailure(reason, "load the file set"),
          }));
      },
    );
    return () => {
      current = false;
    };
  }, [anchor, refresh, revision]);

  return result?.anchor === anchor ? result : null;
}
