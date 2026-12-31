/** A desktop that a test drives by hand. */
import { vi } from "vitest";
import type {
  AgentBrowser,
  AgentBrowserClient,
  AgentBrowserPicture,
} from "@/lib/api/agent-browsers";

export function browser(over: Partial<AgentBrowser> = {}): AgentBrowser {
  return {
    id: "b1",
    chat: "c1",
    agent: null,
    stage: "open",
    address: "http://localhost:5173/issues/43",
    title: "Acme Tracker",
    build: "82",
    purpose: "Rename issue 43",
    record: "43",
    read_only: false,
    doing: null,
    holder: "agent",
    returning: false,
    number: 1,
    closes_at: null,
    question: null,
    live: true,
    ...over,
  };
}

export function fakeClient(first: AgentBrowser[] = [browser()]) {
  let changed: (list: AgentBrowser[]) => void = () => {};
  const pictures: ((picture: AgentBrowserPicture) => void)[] = [];
  const client = {
    list: vi.fn(async () => first),
    listen: vi.fn(async (handler: (list: AgentBrowser[]) => void) => {
      changed = handler;
      return () => {};
    }),
    askedPictures: vi.fn<AgentBrowserClient["askedPictures"]>(async () => []),
    watch: vi.fn(
      ({ onPicture }: Parameters<AgentBrowserClient["watch"]>[0]) =>
        new Promise<void>(() => {
          pictures.push(onPicture);
        }),
    ),
    drawn: vi.fn<AgentBrowserClient["drawn"]>(async () => {}),
    unwatch: vi.fn<AgentBrowserClient["unwatch"]>(async () => {}),
    control: vi.fn<AgentBrowserClient["control"]>(async () => {}),
    input: vi.fn<AgentBrowserClient["input"]>(async () => {}),
  } satisfies AgentBrowserClient;
  return {
    client,
    change: (...list: AgentBrowser[]) => changed(list),
    picture: (picture: AgentBrowserPicture) => pictures.at(-1)!(picture),
  };
}
