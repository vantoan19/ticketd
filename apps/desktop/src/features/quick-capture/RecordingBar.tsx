import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { StatusDot } from "@/components/ui/status-dot";

function clock(seconds: number): string {
  const rest = String(seconds % 60).padStart(2, "0");
  return `${Math.floor(seconds / 60)}:${rest}`;
}

/** All that is left of Quick Capture while the screen is recorded. */
export function RecordingBar({ onStop }: { onStop: () => void }) {
  const [seconds, setSeconds] = useState(0);
  useEffect(() => {
    const started = Date.now();
    const timer = window.setInterval(
      () => setSeconds(Math.floor((Date.now() - started) / 1000)),
      500,
    );
    return () => window.clearInterval(timer);
  }, []);
  return (
    <div
      className="qc-recording"
      role="group"
      aria-label="Screen recording"
      data-tauri-drag-region=""
    >
      <StatusDot tone="recording" size={8} />
      <span role="status">Recording</span>
      <span className="qc-recording-time" role="timer">
        {clock(seconds)}
      </span>
      <Button type="button" size="compact" autoFocus onClick={onStop}>
        <DesktopIcon name="Square" size={12} />
        <span>Stop</span>
      </Button>
    </div>
  );
}
