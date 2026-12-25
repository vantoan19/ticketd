/** Choosing the moment or range a comment is about, from where the player is. */
import { useState } from "react";
import { X } from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { formatTime, type TimeSpan } from "./media-time";

export function TimePicker({
  value,
  onChange,
  currentMs,
}: {
  value: TimeSpan | null;
  onChange: (value: TimeSpan | null) => void;
  /** Where the player is, or null without one. */
  currentMs: () => number | null;
}) {
  const [hint, setHint] = useState("");
  const pick = () => {
    const now = currentMs();
    if (now === null) return;
    setHint("");
    onChange({ start_ms: now, end_ms: null });
  };
  const end = () => {
    const now = currentMs();
    if (now === null || !value) return;
    if (now <= value.start_ms) {
      setHint(
        `Play past ${formatTime({ ...value, end_ms: null })} to end a range there.`,
      );
      return;
    }
    setHint("");
    onChange({ ...value, end_ms: now });
  };
  return (
    <div className="document-discussions-target">
      <Button type="button" variant="paper" size="control" onClick={pick}>
        <DesktopIcon name="MapPin" />
        Use current time
      </Button>
      {value && (
        <>
          <span className="document-discussion-author">
            At {formatTime(value)}
          </span>
          <Button type="button" variant="paper" size="control" onClick={end}>
            End range here
          </Button>
          <IconButton
            label="Comment on the whole File instead"
            size="icon-control"
            onClick={() => {
              setHint("");
              onChange(null);
            }}
          >
            <X />
          </IconButton>
        </>
      )}
      <span role="status" className="document-discussion-author">
        {hint}
      </span>
    </div>
  );
}
