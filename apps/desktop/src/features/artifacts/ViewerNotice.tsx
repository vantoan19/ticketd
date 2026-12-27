import type { ReactNode } from "react";

/** One sentence above a viewer about what it does not show, and what to do. */
export function ViewerNotice({
  children,
  action,
}: {
  children: ReactNode;
  action?: ReactNode;
}) {
  return (
    <div className="viewer-notice" role="status">
      <span>{children}</span>
      {action}
    </div>
  );
}
