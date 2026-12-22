/**
 * Places in a preview that is not one picture: a region of a PDF page, or a passage of
 * an HTML report. Picking one only drafts it; the comment is what pins it.
 */
import { useCallback, useState, type ReactNode } from "react";
import { X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import type { HtmlPlacing } from "@/features/attachments/HtmlStage";
import type { PdfPlacing, PdfReader } from "@/features/attachments/PdfStage";
import type { Discussion, FileLocator } from "@/lib/api/discussions";
import { placeName, placeWords } from "./place-words";
import { RegionLayer } from "./RegionLayer";
import type { Region } from "./region";

export type PreviewPlaceKind = "pdf" | "html";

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
}: {
  kind: PreviewPlaceKind | null;
  /** The bytes on screen: a place drafted on others is dropped. */
  shown: string;
  items: Discussion[];
  onScreen: (item: Discussion) => boolean;
  active: string | null;
  onActive: (id: string) => void;
  onPin: (id: string) => void;
}) {
  const [draft, setDraft] = useState<FileLocator | null>(null);
  const [picking, setPicking] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const [reader, setReader] = useState<PdfReader | null>(null);
  const [pdfShow, setPdfShow] = useState<PdfPlacing["show"]>(null);
  const [htmlShow, setHtmlShow] = useState<HtmlPlacing["show"]>(null);
  const [seen, setSeen] = useState(shown);
  if (seen !== shown) {
    setSeen(shown);
    setDraft(null);
    setPicking(false);
    setNote(null);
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
    const excerpt =
      (await reader?.excerpt(page, region).catch(() => "")) ?? "";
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

  /** Scrolls the preview back to where a discussion is pinned. */
  const show = (item: Discussion) => {
    const locator = item.file?.pinned.locator;
    if (!locator) return;
    onActive(item.id);
    setNote(null);
    if (locator.kind === "pdf_region" && kind === "pdf") {
      setPdfShow({
        page: locator.page,
        y: Math.round(locator.y + locator.height / 2),
      });
    } else if (locator.kind === "html_passage" && kind === "html") {
      const { page, selector, quote } = locator;
      setHtmlShow({ page, selector, quote });
    }
  };

  const name = kind === "pdf" ? "region" : "place";
  const controls: ReactNode = (kind || note) && (
    <>
      {kind && (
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
    draft,
    pdf,
    html,
    controls,
    reference,
    show,
    clear: () => setDraft(null),
    stopPicking: () => setPicking(false),
  };
}
