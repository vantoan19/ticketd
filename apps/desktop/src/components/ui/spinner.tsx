import type { LucideProps } from "lucide-react";
import { cn } from "cn";
import { useDesktopIconSvg } from "@/lib/desktop-glyph";
import "./motion.css";

/**
 * A turning ring. The box around the icon turns, not the icon: the browser moves
 * a box without drawing the page again, and cannot do that for an SVG in a zoomed window.
 */
export function Spinner({
  size = 14,
  strokeWidth = 1.75,
  className,
  ...props
}: LucideProps) {
  const svg = useDesktopIconSvg("LoaderCircle");
  const artwork = svg
    ? svg.includes("<svg")
      ? svg.slice(svg.indexOf(">") + 1, svg.lastIndexOf("</svg>"))
      : svg
    : "";
  return (
    <span data-slot="spinner" className="ui-spin" aria-hidden="true">
      <svg
        width={size}
        height={size}
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        strokeWidth={strokeWidth}
        strokeLinecap="round"
        strokeLinejoin="round"
        focusable="false"
        aria-hidden="true"
        data-glyph="LoaderCircle"
        {...props}
        className={cn("lucide lucide-loader-circle", className)}
        dangerouslySetInnerHTML={{ __html: artwork }}
      />
    </span>
  );
}
