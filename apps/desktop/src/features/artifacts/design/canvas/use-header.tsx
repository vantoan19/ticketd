import { useCallback, useMemo, useState } from "react";
import type { CanvasHeader } from "./header";

/**
 * The header's side of an open canvas: the two places it fills, and the title as
 * the way back to all screens once a canvas is there.
 */
export function useCanvasHeader() {
  const [path, setPath] = useState<HTMLElement | null>(null);
  const [actions, setActions] = useState<HTMLElement | null>(null);
  const [state, setState] = useState<HTMLElement | null>(null);
  const [all, setAll] = useState<{ run: () => void } | null>(null);
  const bindAll = useCallback(
    (run: (() => void) | null) => setAll(run && { run }),
    [],
  );
  const header = useMemo<CanvasHeader>(
    () => ({ path, actions, state, bindAll }),
    [path, actions, state, bindAll],
  );
  return {
    header,
    all: all?.run,
    path: <span className="design-path" ref={setPath} />,
    actions: <span className="design-header-actions" ref={setActions} />,
    state: <span className="design-header-state" ref={setState} />,
  };
}
