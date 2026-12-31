import { useId, type ReactNode } from "react";
import { Alert, AlertActions, AlertDescription } from "@/components/ui/alert";
import { StatusLabel } from "@/components/ui/status-label";
import { ConnectorMark } from "@/features/settings/plugins/PluginsPicture";

/** Something about a connector that waits for the person, above the reply it affected. */
export function ConnectorNote({
  connector,
  title,
  children,
  action,
}: {
  connector: string;
  title: string;
  children: ReactNode;
  /** Its button, described by the title. */
  action?: ((titleId: string) => ReactNode) | undefined;
}) {
  const titleId = useId();
  return (
    <Alert
      role="status"
      presentation="card"
      size="compact"
      data-connector-note=""
    >
      <span className="chat-connector-tile" aria-hidden="true">
        <ConnectorMark id={connector} />
      </span>
      <div className="chat-connector-note-text">
        <span id={titleId}>
          <StatusLabel tone="attention">{title}</StatusLabel>
        </span>
        <AlertDescription>{children}</AlertDescription>
      </div>
      {action && <AlertActions>{action(titleId)}</AlertActions>}
    </Alert>
  );
}
