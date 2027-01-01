import { useState } from "react";

/** One filter dimension, as the menu and the chip row name it. */
export type BuiltInDimension =
  "Status" | "Availability" | "Plan" | "Type" | "Tags" | "Parent";
export type Dimension =
  BuiltInDimension | `tag-group:${string}` | `field:${string}`;

export type FiltersMenuState = {
  open: boolean;
  setOpen: (open: boolean) => void;
  sub: Dimension | null;
  setSub: (sub: Dimension | null) => void;
};

/** Open state for one list's Filters menu and its chips. */
export function useFiltersMenu(): FiltersMenuState {
  const [open, setOpen] = useState(false);
  const [sub, setSub] = useState<Dimension | null>(null);
  return {
    open,
    setOpen: (next) => {
      setOpen(next);
      if (!next) setSub(null);
    },
    sub,
    setSub,
  };
}
