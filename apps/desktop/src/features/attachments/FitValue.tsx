import { Button } from "@/components/ui/button";

/** The zoom level of a docked bar, which is also the way back to Fit. */
export function FitValue({
  scale,
  onFit,
}: {
  scale: number;
  onFit: () => void;
}) {
  const percent = `${Math.round(scale * 100)}%`;
  return (
    <Button
      variant="ghost"
      size="compact"
      aria-label={`Fit, ${percent}`}
      onClick={onFit}
    >
      {percent}
    </Button>
  );
}
