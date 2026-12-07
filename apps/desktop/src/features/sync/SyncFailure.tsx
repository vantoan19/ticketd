import type { ReactNode } from "react";
import { FailureAlert } from "@/components/ui/failure-alert";
import { FieldError } from "@/components/ui/field";
import { RevealButton } from "@/components/ui/reveal-button";
import type { FailureDescription } from "@/lib/api/describe-failure";
import { withoutVerbatim } from "@/lib/paths";

/**
 * A command that failed (compact error Alert with Details), or a value that
 * cannot be saved (a field message, nothing sent).
 */
export function SyncFailure({
  children,
  onRetry,
  actions,
}: {
  children: FailureDescription | string | null;
  onRetry?: () => void;
  /** The fix when Retry cannot help, such as "Use another bucket…". */
  actions?: ReactNode;
}) {
  if (!children) return null;
  return typeof children === "string" ? (
    <FieldError className="mt-3">{children}</FieldError>
  ) : (
    <FailureAlert
      size="compact"
      failure={children}
      className="mt-3"
      {...(onRetry && { onRetry })}
      actions={
        <>
          {children.safetyBackup && (
            <RevealButton
              path={withoutVerbatim(children.safetyBackup)}
              subject="safety backup"
            />
          )}
          {actions}
        </>
      }
    />
  );
}
