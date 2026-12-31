import "./description.css";
import { Card, CardHeader } from "@/components/ui/card";
import { useState, type ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { StatusDot } from "@/components/ui/status-dot";
import { sourceState } from "./ticket-source";
import {
  Popover,
  PopoverBody,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import {
  PopoverFooter,
  PopoverFooterRow,
} from "@/components/ui/popover-footer";
import { TicketDescription } from "./TicketDescription";
import type { Ticket, ExternalSource } from "@/lib/api/client";
import { SourceLink } from "./SourceLink";
import { SourceRail } from "./SourceRail";

function Explanation({
  source,
  field,
  children,
}: {
  source: ExternalSource;
  field: string;
  children?: ReactNode;
}) {
  const edit = children == null && source.url.startsWith("https://");
  return (
    <PopoverContent
      align="start"
      variant="form-footer"
      aria-label={`Read-only ${field}`}
    >
      <PopoverBody>
        <div className="source-readonly-explanation">
          <p>
            {source.provider_name} owns this {field}.
          </p>
          <p className="source-caption">
            Edit it on {source.provider_name}; the change arrives on the next
            refresh.
          </p>
          {children == null && !edit && (
            <span>Edit on {source.provider_name}</span>
          )}
        </div>
      </PopoverBody>
      {children}
      {edit && (
        <PopoverFooter>
          <PopoverFooterRow asChild external>
            <SourceLink url={source.url} icon={false}>
              Edit on {source.provider_name}
            </SourceLink>
          </PopoverFooterRow>
        </PopoverFooter>
      )}
    </PopoverContent>
  );
}

export function ReadOnlyTitle({
  title,
  source,
}: {
  title: string;
  source: ExternalSource;
}) {
  return (
    <h1 className="detail-title">
      <Popover>
        <PopoverTrigger asChild>
          <button type="button" className="source-title-trigger">
            {title}
          </button>
        </PopoverTrigger>
        <Explanation source={source} field="title" />
      </Popover>
    </h1>
  );
}

export function SourceDescription({
  ticket,
  source,
  select,
  revision,
  refresh,
}: {
  ticket: Ticket;
  source: ExternalSource;
  select: (reference: string | null) => void;
  revision: number;
  refresh?: () => Promise<void>;
}) {
  const [open, setOpen] = useState(false);
  const label = source.unavailable ? "Open" : "Edit";
  const state = sourceState(source);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <Card asChild>
        <section
          className="source-description"
          aria-label={`Description from ${source.provider_name}, read-only`}
        >
          <CardHeader asChild>
            <div className="source-readonly-bar">
              <span className="source-card-summary">
                <DesktopIcon name="LockKeyhole" size={14} />
                <span>{source.provider_name} issue</span>
                <span className="ticket-source-state">
                  <span aria-hidden="true">·</span>
                  {state.tone && <StatusDot tone={state.tone} />}
                  <span>{state.text}</span>
                </span>
                {(source.created_at || source.author) && (
                  <span className="source-card-opening">
                    <span aria-hidden="true">·</span>
                    {" opened"}
                    {source.created_at && (
                      <>
                        {" "}
                        <time dateTime={source.created_at}>
                          {new Date(source.created_at).toLocaleDateString(
                            undefined,
                            { dateStyle: "medium" },
                          )}
                        </time>
                      </>
                    )}
                    {source.author && ` by ${source.author}`}
                  </span>
                )}
                <span className="source-readonly-note">
                  <span aria-hidden="true">·</span> local notes stay editable
                </span>
              </span>
              <span className="source-card-actions">
                <PopoverTrigger asChild>
                  <Button
                    variant="paper"
                    size="compact"
                    aria-label="Explain read-only description"
                  >
                    <DesktopIcon
                      name="LockKeyhole"
                      size={14}
                      data-icon="inline-start"
                    />
                    <span>Read-only on {source.provider_name}</span>
                  </Button>
                </PopoverTrigger>
                <Button asChild variant="paper" size="compact">
                  <SourceLink url={source.url}>
                    <span>
                      {label} on {source.provider_name}
                    </span>
                  </SourceLink>
                </Button>
              </span>
            </div>
          </CardHeader>
          <div
            className="markdown-preview description-document"
            onClick={(event) => {
              if (
                !(event.target instanceof Element) ||
                event.target.closest("a, button, input, [role=search]")
              )
                return;
              setOpen(true);
            }}
          >
            <TicketDescription
              ticketId={ticket.id}
              source={ticket.body}
              select={select}
              revision={revision}
            />
          </div>
        </section>
      </Card>
      <Explanation source={source} field="description">
        {refresh && open && (
          <SourceRail ticket={ticket} refresh={refresh} embedded />
        )}
      </Explanation>
    </Popover>
  );
}
