import { useId } from "react";

/** Connect a single control to its label and any rendered hint and error. */
export function useFieldAssociation({
  description = false,
  invalid = false,
}: { description?: boolean; invalid?: boolean } = {}) {
  const id = useId();
  const descriptionId = id + "-description";
  const errorId = id + "-error";
  return {
    label: { htmlFor: id },
    control: {
      id,
      "aria-invalid": invalid || undefined,
      "aria-describedby":
        [invalid && errorId, description && descriptionId]
          .filter(Boolean)
          .join(" ") || undefined,
    },
    description: { id: descriptionId },
    error: { id: errorId, className: "wrap-anywhere" },
  };
}
