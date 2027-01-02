import { useStatusLine } from "@/components/ui/use-status-line";
import { describeFailure } from "@/lib/api/describe-failure";
import { yoursClient } from "./yours-api";

/** Writes a template's file where the person says, and tells how it went. */
export function useShareTemplate() {
  const line = useStatusLine();
  return async function share(name: string, file: string) {
    try {
      const written = await yoursClient.share(name, file);
      if (written) line.show({ message: `Wrote ${written}` });
    } catch (reason) {
      const failure = describeFailure(reason, "share the template");
      line.show({
        message: `${failure.title}. ${failure.sentence}`,
        tone: "error",
        details: failure.details,
      });
    }
  };
}
