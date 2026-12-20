import { fireEvent, screen, waitFor, within } from "@testing-library/react";

/** Host diagnostics belong to Details; workflows can still assert the exact cause there. */
export async function revealFailureDetails(container?: HTMLElement) {
  const trigger = container
    ? await within(container).findByRole("button", { name: "Details" })
    : await waitFor(() => {
        const candidates = screen
          .getAllByRole("button", { name: "Details" })
          .filter((button) => !button.hasAttribute("data-details-toggle"));
        if (candidates.length !== 1) {
          throw new Error(
            `Expected 1 failure Details trigger, found ${candidates.length}`,
          );
        }
        return candidates[0]!;
      });
  if (trigger.getAttribute("aria-expanded") !== "true")
    fireEvent.click(trigger);
}
