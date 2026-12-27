import { isFullTicket } from "./ticket-row";
import { useEffect, useState } from "react";
import type { BrowseTicket, Ticket } from "@/lib/api/client";
import { sourcesClient, type PublicationPreview } from "@/lib/api/sources";
import { useSources } from "@/features/settings/sources/use-sources";

/**
 * Whether any external source is set up in this workspace. Until one is,
 * every ticket is local and nothing says so: no "Local", no Source section,
 * no publishing (DESIGN.md section 7).
 */
export function useSourcesConfigured(): boolean {
  return useSources().entries.some(
    (entry) => entry.saved !== null || entry.integration_revision !== undefined,
  );
}

/**
 * The source a local ticket can be published to: the first connector that
 * declares the publish capability and has a saved configuration, and when it
 * was saved, so changing it in Settings makes the answer change. A connector
 * that is not set up offers nothing to publish to.
 */
export function usePublishTarget(ticket?: Pick<Ticket, "project_id">): {
  provider: string;
  saved: string;
  name: string;
} | null {
  const { entries } = useSources();
  const entry = entries.find(
    (item) =>
      (item.saved !== null ||
        item.integration_revision !== undefined ||
        (item.connector.provider === "github" && ticket?.project_id)) &&
      item.connector.capabilities.includes("publish"),
  );
  return entry
    ? {
        provider: entry.saved?.id ?? entry.connector.provider,
        name: entry.saved?.name ?? entry.connector.name,
        saved: entry.saved?.saved_at ?? entry.integration_revision ?? "",
      }
    : null;
}

/**
 * Whether and how a local ticket can be published, read from the core. It reads
 * again whenever what decides the answer changes (the ticket's title, description,
 * status, trash or attempt, or the source being saved). Text edits keep the
 * rail's action in place while it refreshes. Opening publication reads a new
 * preview for the exact content. A routing or eligibility change clears the
 * previous answer immediately.
 */
export function usePublicationPreview(
  ticket: BrowseTicket | undefined,
  target: { provider: string; saved: string } | null,
): PublicationPreview | null {
  const [result, setResult] = useState<{
    basis: string;
    preview: PublicationPreview;
  } | null>(null);
  const reference = ticket?.reference;
  const full = ticket && isFullTicket(ticket) ? ticket : undefined;
  const routeBasis = JSON.stringify([
    reference,
    ticket?.project_id,
    ticket?.status,
    ticket?.trashed,
    ticket &&
      (isFullTicket(ticket)
        ? ticket.publication?.state
        : ticket.publication_pending),
    target?.provider,
    target?.saved,
  ]);
  const contentBasis = JSON.stringify([
    ticket?.title,
    full?.body ?? ticket?.updated_at,
  ]);
  const provider = target?.provider;

  useEffect(() => {
    if (!provider || !reference) return;
    let active = true;
    sourcesClient.previewPublication(reference, provider).then(
      (found) => {
        if (active) setResult({ basis: routeBasis, preview: found });
      },
      () => {
        if (active) setResult(null);
      },
    );
    return () => {
      active = false;
    };
  }, [provider, reference, routeBasis, contentBasis]);
  return result?.basis === routeBasis ? result.preview : null;
}

/** Desktop wording of the core's eligibility reason; no eligibility decisions here. */
export function publicationReason(preview: PublicationPreview): string {
  if (preview.eligibility.kind === "eligible") return "";
  switch (preview.eligibility.reason) {
    case "status":
      return "Only Todo, In progress and In review tickets can be published.";
    case "source_not_connected":
      return `Connect ${preview.provider_name} in Settings › Ticket sources to publish.`;
    case "trashed":
      return "Restore this ticket from the trash to publish it.";
    case "externally_owned":
      return preview.eligibility.message;
    case "provenance_retained":
      return preview.eligibility.message;
    case "attempt_open":
      return "Settle the previous publication outcome before publishing again.";
    case "unsupported":
      return "This source does not support publication.";
    case "internal_attachments":
    case "invalid_destination":
    case "destination_not_allowed":
    case "preview_required":
      return preview.eligibility.message;
  }
}
