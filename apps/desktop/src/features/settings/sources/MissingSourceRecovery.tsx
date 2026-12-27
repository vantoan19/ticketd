import { useEffect, useId, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { useAddCustomSource } from "@/features/settings/sources/use-add-custom-source";
import { useSourceActivity } from "@/features/tickets/source-activity";
import type { SourceEntry } from "@/lib/api/sources";

export function MissingSourceRecovery({ entry }: { entry: SourceEntry }) {
  const page = useId();
  const schedule = useSourceActivity();
  const [requested, setRequested] = useState(false);
  const release = useRef<(() => void) | undefined>(undefined);
  useEffect(() => () => release.current?.(), []);
  const checking =
    requested &&
    !!schedule.checkCatalogForPage &&
    schedule.checkedCatalogPage !== page;
  const failure = requested && !checking ? schedule.catalogFailure : null;
  function check() {
    if (checking) return;
    setRequested(true);
    if (schedule.checkCatalogForPage)
      release.current = schedule.checkCatalogForPage(page);
    else schedule.readCatalog?.();
  }
  const again = useAddCustomSource({
    expectId: entry.connector.provider,
    onAdded: check,
  });
  const custom = entry.extension && !entry.extension.development;
  return (
    <>
      <div className="settings-actions">
        {custom && (
          <Button
            size="sm"
            variant="outline"
            disabled={again.busy || checking}
            onClick={again.choose}
          >
            Add again…
          </Button>
        )}
        <Button
          size="sm"
          variant="outline"
          disabled={checking || again.busy}
          onClick={check}
        >
          {checking ? "Checking for source…" : "Check for source"}
        </Button>
      </div>
      {failure ? (
        <FailureAlert size="compact" failure={failure} onRetry={check} />
      ) : requested && !checking ? (
        <p role="status">The program is still unavailable.</p>
      ) : null}
      {again.refusal && <p role="alert">{again.refusal}</p>}
      {again.dialog}
    </>
  );
}
