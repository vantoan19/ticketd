import * as React from "react";
import { cn } from "cn";
import "./fields.css";

function Textarea({
  className,
  ...props
}: React.ComponentProps<"textarea"> & { "data-variant"?: string }) {
  return (
    <textarea
      data-slot="textarea"
      className={cn(
        "ui-input flex field-sizing-content min-h-24 w-full px-3 py-2 disabled:cursor-not-allowed",
        // A ticket title stops at a few lines and scrolls quietly.
        props["data-variant"] === "ticket-title" && "q-scroll",
        className,
      )}
      {...props}
    />
  );
}

export { Textarea };
