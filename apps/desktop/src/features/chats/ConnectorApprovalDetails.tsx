import { useState } from "react";
import { Plug } from "lucide-react";
import { Disclosure } from "@/components/ui/disclosure";
import { z } from "zod";
import type { PendingRequest } from "./model";

function replacementText(exact: string) {
  try {
    const parsed = z.object({ text: z.string() }).safeParse(JSON.parse(exact));
    return parsed.success ? parsed.data.text : null;
  } catch {
    return null;
  }
}

/** The preview is plain text. Exact text shows every normalized input value. */
export function ConnectorApprovalDetails({
  approval,
}: {
  approval: NonNullable<PendingRequest["connector_approval"]>;
}) {
  const [exact, setExact] = useState(false);
  const text = replacementText(approval.exact);
  return (
    <div className="chat-connector-approval">
      <p className="chat-connector-place">
        <Plug aria-hidden />
        <span>{approval.place}</span>
      </p>
      {text !== null && (
        <dl className="chat-connector-preview">
          {approval.before !== null && (
            <div>
              <dt>Current text</dt>
              <dd>{approval.before}</dd>
            </div>
          )}
          <div>
            <dt>Replacement text</dt>
            <dd>{text}</dd>
          </div>
        </dl>
      )}
      <Disclosure
        label="Exact text"
        variant="caption"
        open={exact}
        onOpenChange={setExact}
      >
        {exact && <pre>{approval.exact}</pre>}
      </Disclosure>
    </div>
  );
}
