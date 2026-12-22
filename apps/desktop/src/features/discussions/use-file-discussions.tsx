/**
 * Discussions on a File: the viewer's button, the panel beside the File and the pins on a
 * picture. Writing a comment starts no Chat.
 */
import { useRef, useState } from "react";
import { MessageSquare, X } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import {
  discussions,
  type Discussion,
  type FileLocator,
} from "@/lib/api/discussions";
import { placeName } from "./place-words";
import { RegionLayer, type Pin } from "./RegionLayer";
import type { Region } from "./region";
import { usePreviewPlaces, type PreviewPlaceKind } from "./use-preview-places";
import { Composer, Thread } from "./Thread";
import { useDiscussionList } from "./use-discussion-list";
import "./discussions.css";

const WHOLE: FileLocator = { kind: "whole" };

export function useFileDiscussions({
  fileId,
  revisionId,
  shownLocator,
  picture,
  onViewRevision,
  places = null,
  focus,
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
  /** Set when the preview on screen can hold pages' regions or a report's passages. */
  places?: PreviewPlaceKind | null | undefined;
  /** A discussion to open and show, such as one a Chat points back to. */
  focus?: string | undefined;
}) {
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState("");
  const [region, setRegion] = useState<Region | null>(null);
  const [picking, setPicking] = useState(false);
  const [active, setActive] = useState<string | null>(null);
  const toggle = useRef<HTMLButtonElement>(null);
  // Words typed about one File are never sent to another.
  const [draftedOn, setDraftedOn] = useState(fileId);
  if (draftedOn !== fileId) {
    setDraftedOn(fileId);
    setDraft("");
  }
  const list = useDiscussionList({
    sourceId: fileId,
    load: discussions.listFile,
    reloadKey: shownLocator ?? "",
  });
  const { items, write } = list;
  // A region belongs to the bytes it was picked on.
  const shown = `${fileId}/${revisionId}/${shownLocator}`;
  const [pickedOn, setPickedOn] = useState(shown);
  if (pickedOn !== shown) {
    setPickedOn(shown);
    setRegion(null);
    setPicking(false);
    setActive(null);
  }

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
  const preview = usePreviewPlaces({
    kind: places,
    shown,
    items,
    onScreen,
    active,
    onActive: setActive,
    onPin: (id) => {
      setActive(id);
      setOpen(true);
    },
  });
  // Each step happens once: open the thread, then scroll to it when a preview can.
  const [opened, setOpened] = useState<string | null>(null);
  const [placed, setPlaced] = useState<string | null>(null);
  const wanted = items.find((item) => item.id === focus);
  if (focus && wanted) {
    if (opened !== focus) {
      setOpened(focus);
      setOpen(true);
      setActive(focus);
    }
    if (placed !== focus && places) {
      setPlaced(focus);
      preview.show(wanted);
    }
  }
  // A resolved discussion is not listed until asked for.
  const { loaded, resolved, setResolved } = list;
  if (focus && !wanted && loaded && !resolved) setResolved(true);
  const pins: Pin[] = items.flatMap((item, index) => {
    const locator = item.file?.pinned.locator;
    return locator?.kind === "image_region" &&
      !item.resolved_at &&
      onScreen(item)
      ? [{ id: item.id, number: index + 1, region: locator }]
      : [];
  });

  const start = async () => {
    const words = draft.trim();
    if (!fileId || !words) return;
    const to = target(region ?? preview.draft ?? WHOLE);
    const saved = await write(
      JSON.stringify(["start", to, words]),
      "add the comment",
      (requestId) => discussions.startFile(fileId, to, words, requestId),
    );
    if (saved) {
      setDraft("");
      setRegion(null);
      preview.clear();
    }
  };
  const move = (item: Discussion, locator: FileLocator) => {
    const to = target(locator);
    void write(
      JSON.stringify(["relocate", item.id, to]),
      "move the comment",
      (requestId) => discussions.relocateFile(item.id, to, requestId),
    );
  };
  const close = () => {
    setOpen(false);
    setPicking(false);
    preview.stopPicking();
    toggle.current?.focus();
  };

  const button = fileId && (
    <Button
      ref={toggle}
      type="button"
      variant="ghost"
      size="compact"
      aria-pressed={open}
      aria-label={list.unresolved ? `Comments (${list.count})` : "Comments"}
      onClick={() => {
        setOpen(!open);
        setPicking(false);
      }}
    >
      <MessageSquare aria-hidden="true" />
      {list.unresolved > 0 && list.count}
    </Button>
  );

  const panel = fileId && open && (
    <aside
      className="document-discussions file-discussions"
      aria-label="Comments"
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.preventDefault();
        event.stopPropagation();
        close();
      }}
    >
      <header className="document-discussions-head">
        <h2>Comments</h2>
        <Button
          type="button"
          variant="ghost"
          size="compact"
          aria-pressed={list.resolved}
          onClick={() => list.setResolved((value) => !value)}
        >
          Show resolved
        </Button>
        <IconButton label="Close comments" size="icon-compact" onClick={close}>
          <X />
        </IconButton>
      </header>
      {list.failure && (
        <FailureAlert
          size="compact"
          failure={list.failure}
          onRetry={list.reload}
        />
      )}
      <Composer
        label="New comment"
        submit="Comment"
        value={draft}
        onChange={setDraft}
        onSubmit={start}
        placeholder={
          region
            ? "Comment on this region"
            : preview.draft
              ? "Comment on this place"
              : "Comment on the whole File"
        }
      >
        {preview.controls}
        {picture && (
          <div className="document-discussions-target">
            <Button
              type="button"
              variant="outline"
              size="compact"
              aria-pressed={picking}
              onClick={() => setPicking(!picking)}
            >
              {region ? "Pick another region" : "Pick a region"}
            </Button>
            {region && (
              <IconButton
                label="Comment on the whole File instead"
                size="icon-compact"
                onClick={() => setRegion(null)}
              >
                <X />
              </IconButton>
            )}
          </div>
        )}
      </Composer>
      <ul className="document-discussions-list">
        {items.map((item, index) => {
          const anchor = item.file;
          if (!anchor) return null;
          const state = item.anchor_state.state;
          const lost = state === "changed" || state === "unavailable";
          const pinned = anchor.pinned;
          return (
            <Thread
              key={item.id}
              discussion={item}
              readOnly={false}
              selection={null}
              reloadKey={list.reloadKey}
              write={write}
              location={
                <div
                  className="document-discussions-target"
                  aria-current={item.id === active || undefined}
                >
                  <span className="document-discussion-author">
                    {pinned.locator.kind === "image_region"
                      ? `Region ${index + 1}`
                      : placeName(pinned.locator)}
                  </span>
                  {state === "changed" && (
                    <Badge variant="filled">File changed</Badge>
                  )}
                  {state === "unavailable" && (
                    <Badge variant="filled">File unavailable</Badge>
                  )}
                  {anchor.original.filename !== pinned.filename && (
                    <span className="document-discussion-author">
                      First pinned on {anchor.original.filename}
                    </span>
                  )}
                  {pinned.locator.kind === "image_region" && onScreen(item) && (
                    <Button
                      type="button"
                      variant="link"
                      size="inline"
                      onClick={() => setActive(item.id)}
                    >
                      Show region
                    </Button>
                  )}
                  {preview.reference(item)}
                  {state === "changed" &&
                    anchor.reviewed_available &&
                    pinned.revision_id &&
                    pinned.revision_id !== revisionId &&
                    onViewRevision && (
                      <Button
                        type="button"
                        variant="link"
                        size="inline"
                        onClick={() => {
                          if (pinned.revision_id)
                            onViewRevision(pinned.revision_id);
                        }}
                      >
                        View reviewed version
                      </Button>
                    )}
                </div>
              }
              moves={
                lost &&
                !revisionId && (
                  <>
                    <Button
                      type="button"
                      variant="outline"
                      size="compact"
                      disabled={!(picture ? region : preview.draft)}
                      title={
                        (picture ? region : preview.draft)
                          ? undefined
                          : `Pick a ${picture ? "region" : "place"} first`
                      }
                      onClick={() => {
                        const to = picture ? region : preview.draft;
                        if (to) move(item, to);
                      }}
                    >
                      {picture
                        ? "Move to picked region"
                        : "Move to picked place"}
                    </Button>
                    <Button
                      type="button"
                      variant="ghost"
                      size="compact"
                      onClick={() => move(item, WHOLE)}
                    >
                      Move to whole File
                    </Button>
                  </>
                )
              }
            />
          );
        })}
      </ul>
      {list.next !== null && (
        <Button
          type="button"
          variant="ghost"
          size="compact"
          onClick={list.loadMore}
        >
          Show more
        </Button>
      )}
    </aside>
  );

  const overlay = fileId && picture && (
    <RegionLayer
      pins={pins}
      active={active}
      onPin={(id) => {
        setActive(id);
        setOpen(true);
      }}
      picking={picking}
      draft={region}
      onPick={(picked) => {
        setRegion(picked);
        setPicking(false);
      }}
      onCancel={() => setPicking(false)}
    />
  );

  return {
    button,
    panel,
    overlay,
    pdf: preview.pdf,
    html: preview.html,
    open,
    hide: () => {
      setOpen(false);
      setPicking(false);
      preview.stopPicking();
    },
  };
}
