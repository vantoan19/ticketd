import { useEffect } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import { describeFailure } from "@/lib/api/describe-failure";
import { onSourceExtensionShutdownUnconfirmed } from "@/lib/api/sources";

/** A source program may outlive its approval even when no sync is active. */
export function SourceShutdownNotice() {
  const line = useStatusLine();
  useEffect(() => {
    let current = true;
    let unlisten: (() => void) | undefined;
    void onSourceExtensionShutdownUnconfirmed(({ id, message }) => {
      if (!current) return;
      const failure = describeFailure(
        {
          code: "extension_shutdown_unconfirmed",
          message,
        },
        "stop the old source program",
      );
      line.show({
        tone: "error",
        whenIdle: { key: `source-shutdown-${id}` },
        wrap: true,
        message: failure.sentence,
        details: failure.details,
      });
    }).then(
      (dispose) => {
        if (current) unlisten = dispose;
        else dispose();
      },
      () => {},
    );
    return () => {
      current = false;
      unlisten?.();
    };
  }, [line]);
  return null;
}
