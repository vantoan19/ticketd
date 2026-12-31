/** Where the tab of an agent's browser goes among its Chat's Tabs. */
import { useEffect, useEffectEvent } from "react";
import type { AgentBrowser } from "@/lib/api/agent-browsers";
import {
  retitled,
  tabKey,
  type OwnerTabs,
  type TabTarget,
} from "../../owner-tabs";
import { pairSlots } from "./pair";
import { isEnded, useAgentBrowsers } from "./store";

/** The browsers whose tab was placed, so a tab that the person closed stays closed. */
const placed = new WeakMap<OwnerTabs, Set<string>>();

export function agentBrowserTarget(
  browser: AgentBrowser,
  harness: { id: string; name: string },
): TabTarget {
  return {
    kind: "agent-browser",
    browserId: browser.id,
    agent: browser.agent,
    harness,
    title: browser.title || "Browser",
  };
}

export function placeAgentBrowsers(
  store: OwnerTabs,
  browsers: readonly AgentBrowser[],
  {
    harness,
    mayOpen,
    panelShown,
    openPanel,
    all = browsers,
  }: {
    /** Every Chat's browsers, for a tab that shows two. */
    all?: readonly AgentBrowser[];
    harness: { id: string; name: string };
    /** False where the panel would take the Chat's place or cover a tab in front. */
    mayOpen: boolean;
    panelShown: boolean;
    openPanel: () => void;
  },
) {
  const seen = placed.get(store) ?? new Set<string>();
  placed.set(store, seen);
  let shown = panelShown;
  for (const browser of browsers) {
    const target = agentBrowserTarget(browser, harness);
    const key = tabKey(target);
    const tabs = store.snapshot().open;
    if (seen.has(browser.id)) {
      // A page that is gone keeps the title it had.
      if (browser.title) store.update(key, retitled(browser.title));
      continue;
    }
    // One that only waits for a free browser has no tab: the Chat says that it waits.
    if (isEnded(browser) || browser.stage === "queued") continue;
    seen.add(browser.id);
    if (tabs.some((tab) => tab.key === key)) continue;
    // A tab that shows two already shows it in the place of its ended one.
    const shownByPair = tabs.some(
      (tab) =>
        tab.kind === "agent-browser" &&
        tab.pair &&
        pairSlots(tab.pair.slots, all).some((slot) => slot.id === browser.id),
    );
    if (shownByPair) continue;
    const ended = tabs.find(
      (tab) =>
        tab.kind === "agent-browser" &&
        tab.agent === browser.agent &&
        !browsers.some((one) => one.id === tab.browserId && !isEnded(one)),
    );
    if (ended) store.replace(ended.key, target);
    else if (mayOpen && (!shown || tabs.length === 0)) {
      store.open(target);
      openPanel();
      shown = true;
    } else store.addBehind(target);
  }
}

/**
 * Keeps the tabs of the Chat on screen in step with its agents' browsers.
 * Keyboard focus never moves with it.
 */
export function useAgentBrowserTabs({
  chatId,
  harnessId,
  harnessName,
  store,
  enabled,
  panelShown,
  ticketBeside,
  onePane,
  openPanel,
}: {
  chatId: string;
  harnessId: string | undefined;
  harnessName: string | undefined;
  store: OwnerTabs;
  enabled: boolean;
  panelShown: boolean;
  ticketBeside: boolean;
  /** Whether the panel would cover the Chat, read when a tab is placed. */
  onePane: () => boolean;
  openPanel: () => void;
}) {
  const browsers = useAgentBrowsers();
  const place = useEffectEvent(() => {
    if (!harnessId || harnessName === undefined) return;
    placeAgentBrowsers(
      store,
      browsers.filter((one) => one.chat === chatId),
      {
        harness: { id: harnessId, name: harnessName },
        mayOpen: !ticketBeside && !onePane(),
        panelShown,
        openPanel,
        all: browsers,
      },
    );
  });
  useEffect(() => {
    if (enabled) place();
  }, [enabled, browsers, store, harnessId]);
}

const BROWSER_COMMAND = /(^|[\s;&|/\\"'])ticketd(\.exe)?["']?\s+browser\s/;

export const ranBrowserCommand = (command: string | null | undefined) =>
  Boolean(command && BROWSER_COMMAND.test(command));
