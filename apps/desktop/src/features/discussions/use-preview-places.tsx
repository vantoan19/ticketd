/**
 * Places in a preview that is not one picture: a region of a PDF page, a passage of an
 * HTML report, or a time in audio or video. Picking one only drafts it; the comment is
 * what pins it.
 */
import { useCallback, useEffect, useState, type ReactNode } from "react";
import { X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import type { HtmlPlacing } from "@/features/attachments/HtmlStage";
import type { PdfPlacing, PdfReader } from "@/features/attachments/PdfStage";
import type { Discussion, FileLocator } from "@/lib/api/discussions";
import { currentMs, seekTo, type MediaPlacing } from "./media-player";
import { formatTime, type TimeSpan } from "./media-time";
import { placeName, placeWords } from "./place-words";
import { RegionLayer } from "./RegionLayer";
import type { Region } from "./region";
import { TimePicker } from "./TimePicker";

export type PreviewPlaceKind = "pdf" | "html" | "media";

type PdfRegion = Extract<FileLocator, { kind: "pdf_region" }>;

const rect = ({ x, y, width, height }: PdfRegion): Region => ({
  kind: "image_region",
  x,
  y,
  width,
  height,
});

export function usePreviewPlaces({
  kind,
  shown,
  items,
  onScreen,
  active,
  onActive,
  onPin,
  draft,
  setDraft,
}: {
  /** The place picked for the comment being written, kept by the caller. */
  draft: FileLocator | null;
  setDraft: (draft: FileLocator | null) => void;
  kind: PreviewPlaceKind | null;
  /** The bytes on screen: picking on others is abandoned. */
  shown: string;
  items: Discussion[];
  onScreen: (item: Discussion) => boolean;
  active: string | null;
  onActive: (id: string) => void;
  onPin: (id: string) => void;
}) {
  const [picking, setPicking] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const [reader, setReader] = useState<PdfReader | null>(null);
  const [pdfShow, setPdfShow] = useState<PdfPlacing["show"]>(null);
  const [htmlShow, setHtmlShow] = useState<HtmlPlacing["show"]>(null);
  const [player, setPlayer] = useState<HTMLMediaElement | null>(null);
  // Asked for before the player may be there, as when coming back from a Chat.
  const [seek, setSeek] = useState<TimeSpan | null>(null);
  useEffect(() => {
    if (!seek || !player) return;
    let stale = false;
    void seekTo(player, seek).then((there) => {
      if (stale) return;
      setSeek(null);
      if (there) player.focus();
      else setNote("Past the end of this File");
    });
    return () => {
      stale = true;
    };
  }, [seek, player]);
  const [seen, setSeen] = useState(shown);
  if (seen !== shown) {
    setSeen(shown);
    setPicking(false);
    setNote(null);
    setSeek(null);
  }
  const onReader = useCallback(
    (next: PdfReader | null) => setReader(() => next),
    [],
  );
  const lost = () => setNote("Couldn’t find this place in the preview.");

  const pickRegion = async (page: number, region: Region) => {
    setPicking(false);
    const { x, y, width, height } = region;
    // A page whose words cannot be read is still a place.
    const excerpt = (await reader?.excerpt(page, region).catch(() => "")) ?? "";
    setDraft({ kind: "pdf_region", page, x, y, width, height, excerpt });
  };

  const pdf: PdfPlacing | undefined =
    kind === "pdf"
      ? {
          onReader,
          show: pdfShow,
          onShown: (found) => {
            if (!found) lost();
          },
          overlay: (page, current) => {
            const pins = items.flatMap((item, index) => {
              const locator = item.file?.pinned.locator;
              return locator?.kind === "pdf_region" &&
                locator.page === page &&
                !item.resolved_at &&
                onScreen(item)
                ? [{ id: item.id, number: index + 1, region: rect(locator) }]
                : [];
            });
            return (
              <RegionLayer
                pins={pins}
                active={active}
                onPin={onPin}
                picking={picking && current}
                draft={
                  draft?.kind === "pdf_region" && draft.page === page
                    ? rect(draft)
                    : null
                }
                onPick={(region) => void pickRegion(page, region)}
                onCancel={() => setPicking(false)}
              />
            );
          },
        }
      : undefined;

  const html: HtmlPlacing | undefined =
    kind === "html"
      ? {
          picking,
          show: htmlShow,
          onPicked: (place) => {
            setPicking(false);
            setDraft({ kind: "html_passage", ...place });
          },
          onPickEnded: (reason) => {
            setPicking(false);
            if (reason === "unavailable")
              setNote("Nothing to pick in this report.");
          },
          onShown: (found) => {
            if (!found) lost();
          },
        }
      : undefined;

  const media: MediaPlacing | undefined =
    kind === "media" ? { onPlayer: setPlayer } : undefined;

  /** Returns the preview to where a discussion is pinned. */
  const show = (item: Discussion) => {
    const locator = item.file?.pinned.locator;
    if (!locator) return;
    onActive(item.id);
    setNote(null);
    // Never into other bytes than the ones the place was picked on.
    if (!onScreen(item)) return;
    if (locator.kind === "pdf_region" && kind === "pdf") {
      setPdfShow({
        page: locator.page,
        y: Math.round(locator.y + locator.height / 2),
      });
    } else if (locator.kind === "html_passage" && kind === "html") {
      const { page, selector, quote } = locator;
      setHtmlShow({ page, selector, quote });
    } else if (locator.kind === "time" && kind === "media") {
      setSeek({ start_ms: locator.start_ms, end_ms: locator.end_ms });
    }
  };

  const name = kind === "pdf" ? "region" : "place";
  const controls: ReactNode = (kind || note) && (
    <>
      {kind === "media" && (
        <TimePicker
          value={draft?.kind === "time" ? draft : null}
          onChange={(time) => setDraft(time && { kind: "time", ...time })}
          currentMs={() => (player ? currentMs(player) : null)}
        />
      )}
      {(kind === "pdf" || kind === "html") && (
        <div className="document-discussions-target">
          <Button
            type="button"
            variant="outline"
            size="compact"
            aria-pressed={picking}
            onClick={() => {
              setNote(null);
              setPicking(!picking);
            }}
          >
            {draft ? `Pick another ${name}` : `Pick a ${name}`}
          </Button>
          {draft && (
            <>
              <span className="document-discussion-author">
                {placeName(draft)}
              </span>
              <IconButton
                label="Comment on the whole File instead"
                size="icon-compact"
                onClick={() => setDraft(null)}
              >
                <X />
              </IconButton>
            </>
          )}
        </div>
      )}
      {draft && placeWords(draft) && (
        <blockquote className="document-discussions-excerpt">
          {placeWords(draft)}
        </blockquote>
      )}
      {picking && kind === "html" && (
        <p className="document-discussion-author">
          Click a passage in the report, or move with the arrows and press
          Enter. Escape cancels.
        </p>
      )}
      {note && (
        <p className="document-discussion-author" role="status">
          {note}
        </p>
      )}
    </>
  );

  /** What stays readable about a pinned place, whatever the preview can do now. */
  const reference = (item: Discussion): ReactNode => {
    const locator = item.file?.pinned.locator;
    if (locator?.kind === "time")
      return (
        kind === "media" &&
        onScreen(item) && (
          <Button
            type="button"
            variant="link"
            size="inline"
            aria-label={`Play ${formatTime(locator)}`}
            onClick={() => show(item)}
          >
            Play from here
          </Button>
        )
      );
    if (locator?.kind !== "pdf_region" && locator?.kind !== "html_passage")
      return null;
    const canShow =
      (locator.kind === "pdf_region" ? kind === "pdf" : kind === "html") &&
      onScreen(item);
    return (
      <>
        {placeWords(locator) && (
          <blockquote className="document-discussions-excerpt">
            {placeWords(locator)}
          </blockquote>
        )}
        {canShow && (
          <Button
            type="button"
            variant="link"
            size="inline"
            onClick={() => show(item)}
          >
            Show place
          </Button>
        )}
      </>
    );
  };

  return {
    pdf,
    html,
    media,
    controls,
    reference,
    show,
    stopPicking: () => setPicking(false),
  };
}
