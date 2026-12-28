import { useState } from "react";
import { paperFigures } from "./paper-figures";
import "./paper-wait.css";

/** Pair this decorative first-read illustration with one visible status label. */
export function PaperWait() {
  const [figure, setFigure] = useState(() =>
    Math.floor(Math.random() * paperFigures.length),
  );
  return (
    <svg
      key={figure}
      className="paper-wait"
      aria-hidden="true"
      viewBox="-168 -106 336 216"
      onAnimationEnd={() =>
        setFigure((current) => (current + 1) % paperFigures.length)
      }
    >
      {paperFigures[figure]?.map(([opacity, path]) => (
        <path key={path} d={path} fill="currentColor" fillOpacity={opacity} />
      ))}
    </svg>
  );
}
