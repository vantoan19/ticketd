import { useContext, useEffect, useRef, useState, type ReactNode } from "react";
import type { AgentBrowserPicture } from "@/lib/api/agent-browsers";
import { AgentBrowserClientContext, loadAgentBrowserClient } from "./store";

/** A browser that ended its watching without ending is asked again after this. */
const AGAIN_MS = 1000;

function clear(canvas: HTMLCanvasElement) {
  canvas.getContext("2d")?.clearRect(0, 0, canvas.width, canvas.height);
}

function decode(jpeg: string): Promise<ImageBitmap> {
  const bytes = Uint8Array.from(atob(jpeg), (char) => char.charCodeAt(0));
  return createImageBitmap(new Blob([bytes], { type: "image/jpeg" }));
}

/**
 * The live picture of one browser. It asks for pictures only while `watching`,
 * and tells the desktop when each one is on the screen.
 */
export function Picture({
  id,
  watching,
  live,
  label,
  actual,
  onShown,
  children,
}: {
  id: string;
  watching: boolean;
  /** False clears at once: the last picture no longer counts. */
  live: boolean;
  label: string;
  /** At the page's own size, for the pane to scroll, and not fitted to it. */
  actual: boolean;
  /** Says whether a picture is on the screen. */
  onShown: (shown: boolean) => void;
  /** Lies over the picture, in its box. */
  children?: ReactNode;
}) {
  const given = useContext(AgentBrowserClientContext);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [size, setSize] = useState({ width: 800, height: 560 });
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !watching) return;
    const viewer = crypto.randomUUID();
    let closed = false;
    let latest = 0;
    let again: number | undefined;
    void loadAgentBrowserClient(given).then(async (client) => {
      if (closed) return;
      const show = async ({ number, jpeg }: AgentBrowserPicture) => {
        if (closed) return;
        latest = number;
        if (jpeg === null) {
          clear(canvas);
          onShown(false);
        } else {
          const bitmap = await decode(jpeg).catch(() => null);
          if (bitmap && !closed && latest === number) {
            canvas.width = bitmap.width;
            canvas.height = bitmap.height;
            canvas.getContext("2d")?.drawImage(bitmap, 0, 0);
            const { width, height } = bitmap;
            // The same object for the same size: a picture alone renders nothing.
            setSize((was) =>
              was.width === width && was.height === height
                ? was
                : { width, height },
            );
            onShown(true);
          }
          // One that can't be shown must not leave the old one standing.
          if (!bitmap && !closed && latest === number) {
            clear(canvas);
            onShown(false);
          }
          bitmap?.close();
        }
        requestAnimationFrame(() => {
          if (!closed) void client.drawn(viewer, number).catch(() => {});
        });
      };
      await client
        .watch({ id, viewer, onPicture: (picture) => void show(picture) })
        .catch(() => {});
      if (!closed)
        again = window.setTimeout(() => setAttempt((n) => n + 1), AGAIN_MS);
    });
    return () => {
      closed = true;
      window.clearTimeout(again);
      clear(canvas);
      onShown(false);
      void loadAgentBrowserClient(given)
        .then((client) => client.unwatch(viewer))
        .catch(() => {});
    };
  }, [attempt, given, id, onShown, watching]);

  useEffect(() => {
    if (live || !canvasRef.current) return;
    clear(canvasRef.current);
    onShown(false);
  }, [live, onShown]);

  return (
    <div
      className="ab-picture"
      style={{
        width: actual
          ? size.width
          : `min(100cqw, 100cqh * ${size.width / size.height})`,
      }}
    >
      {/* Its size is set where it is drawn: a size from React would clear it. */}
      <canvas ref={canvasRef} role="img" aria-label={label} />
      {children}
    </div>
  );
}
