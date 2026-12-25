import { LoaderCircle } from "@/lib/icons";
import type { LucideProps } from "lucide-react";
import "./motion.css";

/**
 * A turning ring. The box around the icon turns, not the icon: the browser moves
 * a box without drawing the page again, and cannot do that for an SVG in a zoomed window.
 */
export function Spinner(props: LucideProps) {
  return (
    <span data-slot="spinner" className="ui-spin" aria-hidden="true">
      <LoaderCircle size={14} {...props} />
    </span>
  );
}
