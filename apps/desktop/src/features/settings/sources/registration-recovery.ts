import type { StatusLine } from "@/components/ui/use-status-line";
import { describeFailure } from "@/lib/api/describe-failure";

/** A stale or committed confirmation cannot be retried. Close it and refresh the catalog. */
export function recoverRegistrationChange(
  reason: unknown,
  action: "add" | "remove",
  line: StatusLine,
): string | null {
  const failure = describeFailure(reason, `${action} this source`);
  if (action === "remove" && failure.code === "extension_approval_retired") {
    line.show({
      tone: "error",
      wrap: true,
      message:
        "This source changed. Nothing was removed. Review the current program in Ticket sources.",
      details: failure.details,
    });
    return null;
  }
  if (failure.code !== "extension_registration_changed")
    return failure.sentence;
  const outcome = action === "remove" ? "Source removed." : "Source replaced.";
  line.show({
    tone: "error",
    wrap: true,
    message: `${outcome} Connections and Tickets kept. ${failure.sentence}`,
    details: failure.details,
  });
  return null;
}
