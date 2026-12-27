import type { StatusLine } from "@/components/ui/use-status-line";
import { describeFailure } from "@/lib/api/describe-failure";

/** A committed change consumes the confirmation even if the old program did not stop. */
export function recoverRegistrationChange(
  reason: unknown,
  action: "add" | "remove",
  line: StatusLine,
): string | null {
  const failure = describeFailure(reason, `${action} this source`);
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
