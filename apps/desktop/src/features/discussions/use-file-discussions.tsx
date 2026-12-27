/**
 * Discussions on a File: the viewer's button, the panel beside the File and the pins on a
 * picture. Writing a comment starts no Chat.
 */
import { useContext } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  discussions,
  type Discussion,
  type FileLocator,
} from "@/lib/api/discussions";
import { TicketNavigation } from "@/features/tickets/navigation";
import { DiscussionPanel } from "./DiscussionPanel";
import type { Quote } from "./PanelShell";
import { placeName, placeWords } from "./place-words";
import { Thread } from "./Thread";
import { usePlaceDiscussions, WHOLE } from "./use-place-discussions";
import type { PreviewPlaceKind } from "./use-preview-places";

export function useFileDiscussions({
  fileId,
  revisionId,
  shownLocator,
  picture,
  onViewRevision,
  places = null,
  onLeave,
}: {
  /** Null while there is no File to discuss. */
  fileId: string | null;
  /** The earlier revision on screen, if it is not the current one. */
  revisionId?: string | undefined;
  /** The stored bytes on screen, so a replacement is never pinned unseen. */
  shownLocator: string | null;
  /** Whether a picture is showing, which is what can hold a region. */
  picture: boolean;
  onViewRevision?: ((revisionId: string) => void) | undefined;
  /** Set when the preview on screen can hold regions, passages or times. */
  places?: PreviewPlaceKind | null | undefined;
  /** Closes a viewer that would cover the ticket being opened. */
  onLeave?: (() => void) | undefined;
}) {
  const openTicket = useContext(TicketNavigation);
  const moved = (item: Discussion) =>
    item.anchor_state.state === "changed" ||
    item.anchor_state.state === "unavailable";
  const target = (locator: FileLocator) => ({
    revisionId: revisionId ?? null,
    locator,
    expectedLocator: shownLocator,
  });
  const onScreen = (item: Discussion) =>
    !!item.file?.reviewed_available &&
    (revisionId
      ? item.file.pinned.revision_id === revisionId
      : item.anchor_state.state === "attached");
  const found = usePlaceDiscussions({
    subject: {
      sourceId: fileId,
      keptKey: `file:${fileId}`,
      shown:
        shownLocator === null ? "" : `${fileId}/${revisionId}/${shownLocator}`,
      reloadKey: shownLocator ?? "",
      load: discussions.listFile,
      quotedFrom: "About this File",
      wholeLabel: "Whole File",
      start: (locator, words, requestId) =>
        discussions.startFile(fileId!, target(locator), words, requestId),
      askAbout: (locator) => ({
        discussionId: null,
        documentId: null,
        selection: null,
        ...(fileId && { file: { attachmentId: fileId, ...target(locator) } }),
      }),
      onScreen,
      moved,
    },
    picture,
    places,
  });
  const {
    revision,
    open,
    view,
    setView,
    list,
    items,
    drafted,
    region,
    preview,
    pickRegion,
    toggle,
  } = found;
  const { write } = list;
  const move = (item: Discussion, locator: FileLocator) => {
    const to = target(locator);
    void write(
      JSON.stringify(["relocate", item.id, to]),
      "move the comment",
      (requestId) => discussions.relocateFile(item.id, to, requestId),
    );
  };

  const button = fileId && (
    <Button
      ref={toggle}
      type="button"
      variant="ghost"
      size="control"
      aria-pressed={open}
      aria-label={list.unresolved ? `Discussion (${list.count})` : "Discussion"}
      onClick={found.toggleOpen}
    >
      <DesktopIcon name="MessagesSquare" />
      {list.unresolved > 0 && list.count}
    </Button>
  );

  const regionName = (item: Discussion) => {
    const locator = item.file?.pinned.locator;
    if (!locator) return "Discussion";
    return locator.kind === "image_region"
      ? `Region ${items.indexOf(item) + 1}`
      : placeName(locator);
  };
  const quoteOf = (item: Discussion): Quote => {
    const pinned = item.file?.pinned;
    const words =
      (pinned && placeWords(pinned.locator)) || item.anchor?.original_quote;
    if (!pinned) return { label: "Discussion", text: words, lost: moved(item) };
    // Words are filed under their place; a place with none is quoted by name.
    return {
      label: moved(item)
        ? "Original passage"
        : words
          ? regionName(item)
          : pinned.filename,
      text: words || `${regionName(item)} · ${pinned.filename}`,
      lost: moved(item),
    };
  };
  const issueOf = (item: Discussion) => {
    const anchor = item.file;
    if (!anchor || !moved(item)) return null;
    const pinned = anchor.pinned;
    const to = picture ? region : drafted;
    return {
      title:
        item.anchor_state.state === "changed"
          ? "File replaced"
          : "File unavailable",
      text: "The original location is saved. Check the revision before moving the discussion.",
      actions: (
        <>
          {anchor.reviewed_available &&
            pinned.revision_id &&
            pinned.revision_id !== revisionId &&
            onViewRevision && (
              <Button
                type="button"
                variant="edge"
                size="control"
                onClick={() => {
                  if (pinned.revision_id) onViewRevision(pinned.revision_id);
                }}
              >
                View reviewed version
              </Button>
            )}
          {!revisionId && (
            <>
              {pickRegion}
              {preview.controls}
              <Button
                type="button"
                variant="edge"
                size="control"
                disabled={!to}
                onClick={() => {
                  if (to) move(item, to);
                }}
              >
                {picture
                  ? "Move to picked region"
                  : places === "media"
                    ? "Move to picked time"
                    : "Move to picked place"}
              </Button>
              <Button
                type="button"
                variant="edge"
                size="control"
                onClick={() => move(item, WHOLE)}
              >
                Move to whole File
              </Button>
            </>
          )}
        </>
      ),
    };
  };
  const locationOf = (item: Discussion) => {
    const anchor = item.file;
    if (!anchor) return null;
    const pinned = anchor.pinned;
    return (
      <div className="document-discussions-target discussion-location">
        {anchor.original.filename !== pinned.filename && (
          <span className="discussion-muted">
            First pinned on {anchor.original.filename}
          </span>
        )}
        {pinned.locator.kind === "image_region" && onScreen(item) && (
          <Button
            type="button"
            variant="link"
            size="inline"
            onClick={() => setView(item.id)}
          >
            Show region
          </Button>
        )}
        {/* "Original passage" heads the quote, so the place is named here. */}
        {moved(item) && placeWords(pinned.locator) && (
          <span className="discussion-muted">{placeName(pinned.locator)}</span>
        )}
        {preview.reference(item)}
        {/* A discussion that moved has the controls, which say it already. */}
        {!moved(item) && preview.status}
      </div>
    );
  };

  const panel = fileId && open && (
    <DiscussionPanel
      className="file-discussions"
      groups={[{ label: "On the File", items }]}
      words={(item) =>
        (item.file && placeWords(item.file.pinned.locator)) ||
        (item.file?.pinned.locator.kind === "whole"
          ? (item.first_entry?.body ?? "Whole File")
          : regionName(item))
      }
      view={view}
      onView={setView}
      failure={list.failure}
      onRetry={list.reload}
      resolved={list.resolved}
      onResolved={list.setResolved}
      more={list.next === null ? undefined : list.loadMore}
      onClose={found.close}
      fresh={found.fresh}
      thread={(item, chrome) => (
        <Thread
          discussion={item}
          chrome={chrome}
          readOnly={false}
          selection={null}
          canSelect={false}
          whole="File"
          quote={quoteOf(item)}
          location={locationOf(item)}
          issue={issueOf(item)}
          reloadKey={`${list.reloadKey}:${revision}`}
          write={write}
          onLeave={onLeave}
          onResolved={() => {
            list.setResolved(true);
            setView(item.id);
          }}
          onSaved={list.reload}
          onOpenTicket={
            openTicket
              ? (reference) => {
                  onLeave?.();
                  openTicket(reference);
                }
              : undefined
          }
        />
      )}
    />
  );

  return {
    button,
    panel,
    overlay: found.overlay,
    pdf: preview.pdf,
    html: preview.html,
    media: preview.media,
    open,
    hide: found.hide,
  };
}
