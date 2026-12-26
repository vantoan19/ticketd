import {
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { PreviewLoading } from "@/features/attachments/PreviewState";
import type { Deck } from "@/lib/api/artifact-viewers";
import { useRead } from "@/lib/workspace-reads";
import { ArtifactFilePreview } from "../ArtifactFilePreview";
import { artifactPresentationRead } from "../artifact-viewer-reads";
import { PreviewDiscussionContext } from "../preview-discussion";
import { useReportPlace } from "../use-report-place";
import { ViewerNotice } from "../ViewerNotice";
import type { MemberViewerProps } from "../viewer-place";
import "../viewer-notice.css";
import { enter, missingSentence, slideTitle } from "./slide-model";
import { SlideCanvas } from "./SlideCanvas";
import "./slides.css";

/** The widest a slide is drawn, and the room around it and under it. */
const WIDEST = 620;
const AROUND = 48;
const CONTROLS = 40;

/** A read-only deck of one exact version. */
export function PresentationViewer(props: MemberViewerProps) {
  const { artifactId, versionId, file, entry } = props;
  const read = useRead(artifactPresentationRead, {
    artifactId,
    versionId,
    member: file.name,
  });
  const content = read.value;
  if (!content)
    return read.failure ? (
      <FailureState failure={read.failure} onRetry={read.retry} />
    ) : (
      <PreviewLoading />
    );
  if (content.kind === "unreadable")
    return (
      <>
        <ViewerNotice>{content.reason}</ViewerNotice>
        <ArtifactFilePreview file={file} />
      </>
    );
  return <Slides key={JSON.stringify(entry)} {...props} deck={content.deck} />;
}

function Slides({
  file,
  entry,
  onPlace,
  deck,
}: MemberViewerProps & { deck: Deck }) {
  const [state, setState] = useState(() => enter(deck, entry));
  const [original, setOriginal] = useState(false);
  const [room, setRoom] = useState({ width: 0, height: 0 });
  const stage = useRef<HTMLDivElement>(null);
  const index = Math.min(state.index, deck.slides.length - 1);
  const slide = deck.slides[index]!;
  const count = deck.slides.length;
  useReportPlace({ kind: "slide", number: index + 1, id: slide.id }, onPlace);
  const discussion = useContext(PreviewDiscussionContext);
  const onFacts = discussion?.onFacts;
  const marks = discussion?.marks;
  useEffect(() => {
    if (!original)
      onFacts?.({
        member: file.name,
        picture: false,
        places: null,
        exact: "slide",
      });
  }, [onFacts, file.name, original]);

  useLayoutEffect(() => {
    const box = stage.current;
    if (!box) return;
    const measure = () =>
      setRoom({ width: box.clientWidth, height: box.clientHeight });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(box);
    return () => observer.disconnect();
  }, [original]);

  const go = (next: number) =>
    setState({
      index: Math.min(count - 1, Math.max(0, next)),
      notice: null,
    });

  function keys(event: KeyboardEvent) {
    if (event.altKey || event.metaKey || event.ctrlKey) return;
    const next =
      event.key === "ArrowRight" || event.key === "PageDown"
        ? index + 1
        : event.key === "ArrowLeft" || event.key === "PageUp"
          ? index - 1
          : event.key === "Home"
            ? 0
            : event.key === "End"
              ? count - 1
              : null;
    if (next === null || event.defaultPrevented) return;
    event.preventDefault();
    go(next);
  }

  if (original)
    return (
      <>
        <ViewerNotice
          action={
            <Button
              variant="ghost"
              size="compact"
              onClick={() => setOriginal(false)}
            >
              Back to slides
            </Button>
          }
        >
          The original file
        </ViewerNotice>
        <ArtifactFilePreview file={file} />
      </>
    );

  const width = Math.max(
    120,
    Math.min(
      WIDEST,
      room.width - AROUND,
      ((room.height - AROUND - CONTROLS) * deck.width) / deck.height,
    ),
  );
  const missing = missingSentence(slide.missing);
  const title = slideTitle(slide);
  return (
    <div className="slides-viewer">
      {state.notice && <ViewerNotice>{state.notice}</ViewerNotice>}
      {missing && (
        <ViewerNotice
          action={
            <Button
              variant="ghost"
              size="compact"
              onClick={() => setOriginal(true)}
            >
              View file
            </Button>
          }
        >
          {missing}
        </ViewerNotice>
      )}
      <div
        ref={stage}
        className="slides-stage q-scroll"
        role="region"
        aria-label={`Slides of ${file.name}`}
        tabIndex={0}
        onKeyDown={keys}
      >
        <div className="slides-column" style={{ width }}>
          {room.width > 0 && (
            <SlideCanvas
              deck={deck}
              slide={slide}
              scale={width / deck.width}
              label={`Slide ${index + 1} of ${count}${title && `: ${title}`}`}
            />
          )}
          <div className="slides-controls">
            <IconButton
              label="Previous slide"
              size="icon-compact"
              disabled={index === 0}
              onClick={() => go(index - 1)}
            >
              <DesktopIcon name="ChevronLeft" />
            </IconButton>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <button
                  type="button"
                  className="slides-count"
                  aria-label={`Slide ${index + 1} of ${count}, choose a slide`}
                >
                  {index + 1} / {count}
                </button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="start">
                <DropdownMenuRadioGroup
                  value={String(index)}
                  onValueChange={(value) => go(Number(value))}
                >
                  {deck.slides.map((each, position) => (
                    <DropdownMenuRadioItem
                      key={each.id}
                      value={String(position)}
                    >
                      {position + 1}. {slideTitle(each) || "Untitled slide"}
                    </DropdownMenuRadioItem>
                  ))}
                </DropdownMenuRadioGroup>
              </DropdownMenuContent>
            </DropdownMenu>
            <IconButton
              label="Next slide"
              size="icon-compact"
              disabled={index === count - 1}
              onClick={() => go(index + 1)}
            >
              <DesktopIcon name="ChevronRight" />
            </IconButton>
            {marks && (
              <span className="slides-comment">
                <Button
                  variant="ghost"
                  size="compact"
                  onClick={() =>
                    marks.pick({
                      kind: "slide",
                      number: index + 1,
                      id: slide.id,
                      title,
                    })
                  }
                >
                  <DesktopIcon name="MessageSquarePlus" />
                  Comment on slide
                </Button>
              </span>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
