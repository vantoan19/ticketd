import { Skeleton } from "@/components/ui/skeleton";

export function FilesListLoading({
  count = 5,
  label = "Loading files",
}: {
  count?: number;
  label?: string;
}) {
  return (
    <div role="status">
      <span className="sr-only">{label}</span>
      <div aria-hidden="true" className="attachment-rows">
        {Array.from({ length: count }, (_, index) => (
          <div key={index} className="attachment-mrow-main">
            <Skeleton className="h-9 w-12 shrink-0" />
            <div className="attachment-mrow-text gap-2">
              <Skeleton className="h-3 w-3/4" />
              <Skeleton className="h-3 w-1/2" />
            </div>
          </div>
        ))}
      </div>
    </div>
  );
}
