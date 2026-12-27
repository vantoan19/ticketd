import "./run-view.css";

/** Above the composer of a Chat the person took over from a run. */
export function TakenOverLine({
  automationName,
  onViewRun,
}: {
  automationName: string;
  onViewRun: () => void;
}) {
  return (
    <>
      <span className="auto-handoff">
        <strong>You took over this Chat. </strong>
        {automationName
          ? `The run of “${automationName}” ended here.`
          : "The run ended here."}
      </span>
      <button type="button" className="settings-link" onClick={onViewRun}>
        View run
      </button>
    </>
  );
}
