import { MarkdownDocument } from "@/features/markdown/MarkdownDocument";
import { ContentFrame, type ContentState } from "./ContentFrame";

const checklist = `# Release checklist

Start with the path a reviewer will follow. Open the release notes, visit a linked document and come back to the same paragraph.

## Before review

- Confirm the release number and date.
- Check the names of linked documents.
- Read the summary at the narrowest supported width.

## Keyboard checks

Use Tab to move through the available actions. Press Enter on the selected action and check where focus returns after you close it.

## Refresh while reading

Scroll to this paragraph and refresh the document. Keep reading while the new result arrives. The header should stay visible and this paragraph should remain in place.

## Handoff

Record any outstanding issues and the checks you completed. Include the exact revision so another reviewer can repeat the work.`;

export function Reader({ initial }: ContentState) {
  return (
    <ContentFrame key={initial} initial={initial} title="Documents">
      <article
        tabIndex={0}
        className="q-scroll min-h-0 flex-1 overflow-auto px-4 py-6 sm:px-8"
        aria-label="Release checklist"
      >
        <div className="mx-auto max-w-[640px]">
          <MarkdownDocument source={checklist} />
        </div>
      </article>
    </ContentFrame>
  );
}
