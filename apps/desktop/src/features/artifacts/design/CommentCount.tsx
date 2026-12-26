import { DesktopIcon } from "@/components/ui/desktop-icon";

/** The open comments on one screen of a large Design. */
export function CommentCount({ count }: { count: number }) {
  return (
    <span className="design-count">
      <DesktopIcon name="MessageSquare" size={12} />
      {count}
      <span className="sr-only">
        {" "}
        open {count === 1 ? "comment" : "comments"}
      </span>
    </span>
  );
}
