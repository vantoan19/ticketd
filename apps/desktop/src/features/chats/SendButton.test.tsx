// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { SendButton } from "@/features/chats/SendButton";

afterEach(cleanup);

test("SendButton split menu renders icon-led Steer now and Queue items with right-aligned DropdownMenuShortcut", async () => {
  const onSteer = vi.fn();
  const onQueue = vi.fn();
  render(
    <SendButton
      controls={{
        send: "queue",
        enabled: true,
        queues: true,
        steers: true,
        effect: "Joins after the current tool finishes",
      }}
      busy={false}
      onSteer={onSteer}
      onQueue={onQueue}
    />,
  );

  expect(screen.getByRole("button", { name: "Queue" })).toBeTruthy();
  const caret = screen.getByRole("button", { name: "More ways to send" });
  fireEvent.keyDown(caret, { key: "Enter" });
  await act(async () => {});

  const menu = screen.getByRole("menu");
  const items = within(menu).getAllByRole("menuitem");
  expect(items).toHaveLength(2);
  for (const item of items) {
    expect(item.querySelector("svg[aria-hidden]")).not.toBeNull();
    expect(
      item.querySelector('[data-slot="dropdown-menu-shortcut"]'),
    ).not.toBeNull();
  }
  expect(menu.querySelectorAll('[data-slot="kbd"]')).toHaveLength(0);
  expect(within(menu).getByText("Steer now")).toBeTruthy();
  expect(
    within(menu).getByText("Joins after the current tool finishes"),
  ).toBeTruthy();

  fireEvent.click(within(menu).getByRole("menuitem", { name: /Queue/ }));
  expect(onQueue).toHaveBeenCalledTimes(1);
  expect(onSteer).not.toHaveBeenCalled();

  fireEvent.keyDown(caret, { key: "Enter" });
  await act(async () => {});
  fireEvent.click(
    within(screen.getByRole("menu")).getByRole("menuitem", {
      name: /Steer now/,
    }),
  );
  expect(onSteer).toHaveBeenCalledTimes(1);
});

test("SendButton renders no split menu trigger for plain Send or Queue modes", () => {
  const { rerender } = render(
    <SendButton
      controls={{ send: "send", enabled: true }}
      busy={false}
      onSteer={vi.fn()}
      onQueue={vi.fn()}
    />,
  );
  expect(screen.getByRole("button", { name: "Send" })).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "More ways to send" }),
  ).toBeNull();

  rerender(
    <SendButton
      controls={{ send: "queue", enabled: true }}
      busy={false}
      onSteer={vi.fn()}
      onQueue={vi.fn()}
    />,
  );
  expect(screen.getByRole("button", { name: "Queue" })).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "More ways to send" }),
  ).toBeNull();
});

test.each(["ctrlKey", "metaKey"] as const)(
  "the Steer chord with %s steers when Queue is the focused item",
  async (modifier) => {
    const onSteer = vi.fn();
    const onQueue = vi.fn();
    render(
      <SendButton
        controls={{ send: "queue", enabled: true, queues: true, steers: true }}
        busy={false}
        onSteer={onSteer}
        onQueue={onQueue}
      />,
    );
    const caret = screen.getByRole("button", { name: "More ways to send" });
    fireEvent.keyDown(caret, { key: "Enter" });
    await act(async () => {});
    const queue = screen.getByRole("menuitem", { name: /Queue/ });
    queue.focus();

    fireEvent.keyDown(queue, { key: "Enter", [modifier]: true });

    expect(onSteer).toHaveBeenCalledTimes(1);
    expect(onQueue).not.toHaveBeenCalled();
    expect(screen.queryByRole("menu")).toBeNull();
  },
);
