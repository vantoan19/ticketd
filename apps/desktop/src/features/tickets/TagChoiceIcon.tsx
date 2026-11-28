import { Minus } from "lucide-react";

/** A quiet hollow dot for a neutral tag, or a dash for a group's empty choice. */
export function TagChoiceIcon({ empty = false }: { empty?: boolean }) {
  return empty ? (
    <Minus aria-hidden className="text-muted-foreground" />
  ) : (
    <span aria-hidden className="grid size-4 shrink-0 place-items-center">
      <span className="size-1.5 rounded-full border border-muted-foreground" />
    </span>
  );
}
