import { useEffect } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import { describeFailure } from "@/lib/api/describe-failure";
import { onSourceExtensionShutdownUnconfirmed } from "@/lib/api/sources";

/** Scheduled sync can detect that an old program may still be running. */
export function SourceShutdownNotice() {
  const line = useStatusLine();
  useEffect(() => {
    let current = true;
    let unlisten: (() => void) | undefined;
    void onSourceExtensionShutdownUnconfirmed((message) => {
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
        wrap: true,
        message: `An update from the old source program was skipped. ${failure.sentence}`,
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
