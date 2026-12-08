import { RefreshCw } from "lucide-react";
import {
  Alert,
  AlertActions,
  AlertDescription,
  AlertTitle,
} from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { SourceIcon } from "@/features/settings/sources/SourceIcon";
import type { Ticket } from "@/lib/api/client";
import { TakeOwnership } from "./TakeOwnership";
import { useTicketRefresh } from "./useTicketRefresh";
import { SourceLink } from "./SourceLink";
import { externalSource, unavailableNotice } from "./ticket-source";

/**
 * A recessed notice at the top of the document column while the ticket's source
 * cannot be read. It says what failed and since when, that nothing was deleted or
 * completed, and offers Retry and Take ownership (a confirmed, separate decision).
 */
export function SourceUnavailableNotice({
  ticket,
  refresh,
  primary = true,
  hidden = false,
}: {
  ticket: Ticket;
  refresh: () => Promise<void>;
  primary?: boolean;
  hidden?: boolean;
}) {
  const {
    running: retrying,
    failure,
    run: retry,
  } = useTicketRefresh(ticket.reference, refresh);
  const source = externalSource(ticket);
  const notice = source ? unavailableNotice(source) : null;
  if (!source || !notice || hidden) return null;
  const name = source.provider_name;
  return (
    <Alert
      presentation="card"
      tone="attention"
      role="region"
      aria-label={notice.title}
      className="mb-6"
    >
      <AlertTitle>
        {notice.canRetry === false && source.provider_icon_svg && (
          <SourceIcon svg={source.provider_icon_svg} size={16} />
        )}
        {notice.title}
      </AlertTitle>
      <AlertDescription>
        {notice.detail.split(source.display).map((part, index) => (
          <span key={index}>
            {index > 0 && <code>{source.display}</code>}
            {part}
          </span>
        ))}
      </AlertDescription>
      <AlertActions
        leading={
          <>
            <SourceLink url={source.url}>Open on {name}</SourceLink>
            {notice.canRetry !== false && retrying && (
              <span role="status">Refreshing {name}…</span>
            )}
            {notice.canRetry !== false && failure && !retrying && (
              <span role="alert">Still unavailable. {failure.sentence}</span>
            )}
          </>
        }
        trailing={
          <>
            <TakeOwnership
              ticket={ticket}
              refresh={refresh}
              variant="outline"
            />
            {notice.canRetry !== false && (
              <Button
                size="compact"
                variant={primary ? "default" : "outline"}
                disabled={retrying}
                onClick={() => void retry(true)}
              >
                <RefreshCw aria-hidden="true" />
                Retry now
              </Button>
            )}
          </>
        }
      />
    </Alert>
  );
}
