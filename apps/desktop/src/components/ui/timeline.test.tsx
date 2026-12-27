// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { ArrowUp, Bell } from "lucide-react";
import { afterEach, expect, it } from "vitest";
import { Card } from "@/components/ui/card";
import {
  EventGroup,
  EventRow,
  SpineRow,
  Timeline,
} from "@/components/ui/timeline";

afterEach(cleanup);

it("lists events and cards as items of one list, the badge icon hidden from the name", () => {
  render(
    <Timeline aria-label="Activity">
      <EventRow icon={Bell} meta="· codex · now">
        Status Open → Done
      </EventRow>
      <li>
        <Card>An update</Card>
      </li>
    </Timeline>,
  );
  const items = within(screen.getByRole("list")).getAllByRole("listitem");
  expect(items).toHaveLength(2);
  expect(items[0]!.textContent).toBe("Status Open → Done· codex · now");
  expect(items[0]!.querySelector("svg")?.getAttribute("aria-hidden")).toBe(
    "true",
  );
});

it("renders spine-aligned nodes and expandable event groups when variant is spine", () => {
  render(
    <Timeline variant="spine" aria-label="Activity">
      <SpineRow icon={ArrowUp} time="10m ago">
        <button type="button" className="ui-spine-action">
          Latest update shown above
        </button>
      </SpineRow>
      <EventGroup
        icon="History"
        summary="3 changes: status"
        time="38m ago"
        chevron
      >
        <EventRow icon={Bell}>Status Todo → In review</EventRow>
      </EventGroup>
    </Timeline>,
  );

  const list = screen.getByRole("list", { name: "Activity" });
  expect(list.getAttribute("data-variant")).toBe("spine");
  const spineNode = list.querySelector('[data-slot="spine-node"]');
  expect(spineNode).not.toBeNull();
  expect(spineNode?.querySelector("svg")?.getAttribute("aria-hidden")).toBe(
    "true",
  );

  const toggle = within(list).getByRole("button", {
    name: "3 changes: status",
  });
  const badge = toggle.querySelector(".ui-event-row-badge svg");
  expect(badge?.getAttribute("aria-hidden")).toBe("true");
  expect(badge?.getAttribute("focusable")).toBe("false");
  expect(toggle.querySelector(".ui-event-group-chevron")).not.toBeNull();
  fireEvent.click(toggle);
  expect(within(list).getByText("Status Todo → In review")).toBeTruthy();
});
