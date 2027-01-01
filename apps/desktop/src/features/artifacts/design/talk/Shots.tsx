/** What came of a request: the same piece of a screen before and now, or the new screens. */
import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { TalkChange, TalkPin } from "@/lib/api/design-conversation";
import { useDesignPicture } from "../../design-picture/use-design-picture";
import { useTalkActions } from "./actions";

/** How far down the screen the first comment on it sits, as a share of the screen. */
function heightOf(screen: string, pins: TalkPin[]) {
  for (const pin of pins) {
    const locator = pin.pinned?.locator;
    if (locator?.kind !== "design") continue;
    if ((locator.state ?? locator.screen) !== screen) continue;
    return locator.y / 10_000;
  }
  return 0;
}

function Cut({
  versionId,
  screen,
  at,
  word,
}: {
  versionId: string;
  screen: string;
  at: number;
  word: string;
}) {
  const { artifactId } = useTalkActions();
  const { url } = useDesignPicture(
    { artifactId, versionId },
    { screen, width: 390 },
  );
  return (
    <span className="talk-cut">
      <span>
        {url && (
          <img
            src={url}
            alt=""
            style={{ objectPosition: `50% ${Math.round(at * 100)}%` }}
          />
        )}
      </span>
      <small>{word}</small>
    </span>
  );
}

export function Shots({
  change,
  pins,
}: {
  change: TalkChange;
  pins: TalkPin[];
}) {
  const { showChange } = useTalkActions();
  if (!change.screens.length) return null;
  return (
    <div className="talk-shots">
      {change.screens.map((screen) => {
        const at = heightOf(screen.id, pins);
        const before = screen.added ? null : change.before_version_id;
        return (
          <button
            key={screen.id}
            type="button"
            className="talk-shot"
            aria-label={`Show ${screen.title} in version ${change.number}`}
            onClick={() => showChange(change, screen.id)}
          >
            {before ? (
              <>
                <Cut
                  versionId={before}
                  screen={screen.id}
                  at={at}
                  word="Before"
                />
                <DesktopIcon name="ArrowRight" size={14} />
                <Cut
                  versionId={change.version_id}
                  screen={screen.id}
                  at={at}
                  word="Now"
                />
              </>
            ) : (
              <Cut
                versionId={change.version_id}
                screen={screen.id}
                at={at}
                word={screen.title}
              />
            )}
          </button>
        );
      })}
      {change.more > 0 && (
        <button
          type="button"
          className="talk-shot"
          aria-label={`Show version ${change.number}, ${change.more} more screens`}
          onClick={() => showChange(change, change.screens[0]!.id)}
        >
          <span className="talk-rest">+{change.more}</span>
        </button>
      )}
    </div>
  );
}
