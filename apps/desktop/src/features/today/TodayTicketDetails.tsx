import { useRead, ticketRead } from "@/lib/workspace-reads";

export function TodayTicketDetails({ reference }: { reference: string }) {
  const { value: ticket, failure } = useRead(ticketRead, reference);
  if (failure)
    return (
      <p className="p-2 text-sm text-muted-foreground">{failure.title}.</p>
    );
  if (!ticket) return null;
  const blockers = ticket.prerequisites.filter(({ unresolved }) => unresolved);
  return (
    <div className="space-y-2 py-2 pl-7 text-sm">
      <p className="text-muted-foreground">
        {ticket.reference} · {ticket.project_status?.name ?? ticket.status}
      </p>
      {blockers.length > 0 && (
        <p className="text-muted-foreground">
          Waiting for {blockers.map(({ reference }) => reference).join(", ")}
        </p>
      )}
      {ticket.body && (
        <p className="whitespace-pre-wrap break-words">{ticket.body}</p>
      )}
    </div>
  );
}
