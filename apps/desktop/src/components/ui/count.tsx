import * as React from "react";
import { cn } from "cn";
import { CrossfadeText } from "@/components/ui/motion";
import { formatCount, ofTotal } from "@/lib/format";

/**
 * A count beside the label it counts, in caption-size tabular numbers. A
 * number or word that changes crossfades in place (DESIGN.md section 12); every
 * count in the app gets that from here, and the short form of a large number
 * ("12k", with the exact one for screen readers). `of` makes it "3 of 12".
 */
function Count({
  className,
  children,
  of,
  ...props
}: React.ComponentProps<"span"> & { of?: number | undefined }) {
  let content = children;
  if (typeof children === "number" || typeof children === "string") {
    const number = typeof children === "number" ? children : null;
    const text =
      number === null
        ? String(children)
        : of === undefined
          ? formatCount(number)
          : ofTotal(number, of);
    const exact =
      number !== null && (number >= 10_000 || (of ?? 0) >= 10_000)
        ? of === undefined
          ? String(number)
          : `${number} of ${of}`
        : null;
    content =
      exact === null ? (
        <CrossfadeText>{text}</CrossfadeText>
      ) : (
        <>
          <span aria-hidden="true">
            <CrossfadeText>{text}</CrossfadeText>
          </span>
          <span className="sr-only">{exact}</span>
        </>
      );
  }
  return (
    <span data-slot="count" className={cn("ui-count", className)} {...props}>
      {content}
    </span>
  );
}

export { Count };
