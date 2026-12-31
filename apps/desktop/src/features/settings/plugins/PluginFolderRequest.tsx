import { useEffect, useRef, useState } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import { describeFailure } from "@/lib/api/describe-failure";
import { pluginFoldersClient } from "@/lib/api/plugin-folders";
import { PluginFolderDialog } from "./PluginFolderDialog";

/** A CLI or file-open request can arrive on any page. Approval stays in the desktop dialog. */
export function PluginFolderRequest({
  paused = false,
  onAdded,
}: {
  paused?: boolean;
  onAdded: () => void;
}) {
  const [queue, setQueue] = useState<{ key: number; folder: string }[]>([]);
  const [retry, setRetry] = useState(0);
  const nextKey = useRef(0);
  const statusLine = useStatusLine();

  useEffect(() => {
    const controller = new AbortController();
    let dismiss: (() => void) | void;
    function report(reason: unknown) {
      if (controller.signal.aborted) return;
      const failure = describeFailure(reason, "load plugin requests");
      dismiss?.();
      dismiss = statusLine.show({
        message: failure.title,
        tone: "error",
        details: failure.details,
        action: { label: "Retry", run: () => setRetry((count) => count + 1) },
      });
    }
    const subscription = pluginFoldersClient
      .listen(
        (folder) => {
          if (controller.signal.aborted) return;
          dismiss?.();
          const request = { key: nextKey.current++, folder };
          setQueue((queue) => [...queue, request]);
        },
        report,
        controller.signal,
      )
      .catch(report);
    return () => {
      controller.abort();
      dismiss?.();
      void subscription.then((unlisten) => unlisten?.());
    };
  }, [retry, statusLine]);

  const request = queue[0];
  return request && !paused ? (
    <PluginFolderDialog
      key={request.key}
      request={request}
      external
      onAdded={onAdded}
      onClose={() => setQueue((queue) => queue.slice(1))}
    />
  ) : null;
}
