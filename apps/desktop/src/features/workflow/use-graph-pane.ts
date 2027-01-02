import { useCallback, useState } from "react";

/** Keep the fit tied to the graph's content pane, including a docked editor. */
export function useGraphPane() {
  const [size, setSize] = useState({ width: 0, height: 0 });
  const canvas = useCallback((element: HTMLDivElement | null) => {
    if (!element) return;
    const measure = () => {
      const width = element.clientWidth;
      const height = element.clientHeight;
      setSize((previous) =>
        previous.width === width && previous.height === height
          ? previous
          : { width, height },
      );
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  return { canvas, paneWidth: size.width, paneHeight: size.height };
}
