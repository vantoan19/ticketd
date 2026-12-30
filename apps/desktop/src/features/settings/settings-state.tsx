import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { agentSkillsClient, type AgentSkill } from "@/lib/api/agent-skills";
import { useBrowserSupported } from "@/lib/api/browser-support";
import { client, type AgentUpdate } from "@/lib/api/client";
import { cliClient, type CliStatus } from "@/lib/api/cli";
import { useNotificationPermission } from "@/lib/notification-permission";
import { setPreference, usePreferences } from "@/lib/preferences";
import { useOnWorkspaceChange } from "@/lib/workspace-change";
import { useSyncStatus } from "@/features/sync/sync-status";
import { useSources } from "@/features/settings/sources/use-sources";
import { useChatClient } from "@/features/chats/client-core";
import {
  chatNeedsSetup,
  cliNeedsSetup,
  skillsNeedSetup,
} from "@/features/settings/settings-indicators";
import { deriveSetup } from "@/features/setup/setup-state";

import { pageNeedingYou } from "@/features/settings/settings-needs";
import { useNeedsFrom } from "@/features/settings/use-needs";
import type {
  SettingsPageId,
  SettingsSectionId,
} from "@/features/settings/settings-sections";
import {
  SettingsStateContext,
  type IndicatorSection,
  type SettingsRead,
  type SettingsTarget,
} from "@/features/settings/use-settings-state";

type SettingsStateLazy = typeof import("./settings-state-lazy");

let resolvedSettingsLazy: SettingsStateLazy | null = null;
let loadingSettingsLazy: Promise<SettingsStateLazy> | null = null;

function loadSettingsLazy(): Promise<SettingsStateLazy> {
  if (resolvedSettingsLazy) return Promise.resolve(resolvedSettingsLazy);
  if (!loadingSettingsLazy) {
    loadingSettingsLazy = import("./settings-state-lazy")
      .then((module) => {
        resolvedSettingsLazy = module;
        return module;
      })
      .catch((error: unknown) => {
        loadingSettingsLazy = null;
        throw error;
      });
  }
  return loadingSettingsLazy;
}

/** Defers startup work until after Frame 1 paints, cancelling cleanly on unmount. */
function deferAfterFirstFrame(task: () => void): () => void {
  let frame: number | undefined;
  let timer: number | undefined;
  let cancelled = false;
  const run = () => {
    timer = undefined;
    if (!cancelled) task();
  };
  if (typeof window.requestAnimationFrame === "function") {
    frame = window.requestAnimationFrame(() => {
      frame = undefined;
      if (!cancelled) {
        timer = window.setTimeout(run, 0);
      }
    });
  } else {
    timer = window.setTimeout(run, 0);
  }
  return () => {
    cancelled = true;
    if (frame !== undefined) window.cancelAnimationFrame(frame);
    if (timer !== undefined) window.clearTimeout(timer);
  };
}

/** Holds what the nav and the pages share while Settings is open. */
export function SettingsStateProvider({
  active = true,
  onOpenPage = () => {},
  needsPageRef,
  children,
}: {
  /** Opens a Settings page; the page that is open belongs to the parent. */
  onOpenPage?: (page: SettingsPageId) => void;
  /** False while Settings is closed; indicators are read at startup and on each open. */
  active?: boolean;
  /**
   * Kept up to date with the first page that needs the person, which the app
   * reads when Settings opens (`initialSettingsPage`).
   */
  needsPageRef?: RefObject<SettingsSectionId | null>;
  children: ReactNode;
}) {
  const [lazy, setLazy] = useState<SettingsStateLazy | null>(
    () => resolvedSettingsLazy,
  );
  const [query, setQuery] = useState("");
  const [navOpen, setNavOpen] = useState(false);
  const [target, setTarget] = useState<SettingsTarget | null>(null);
  const targets = useRef(0);
  const openSetting = useCallback(
    (page: SettingsPageId, title: string) => {
      targets.current += 1;
      setTarget({ page, title, id: targets.current });
      onOpenPage(page);
    },
    [onOpenPage],
  );
  const clearTarget = useCallback(() => setTarget(null), []);
  const [needsSetup, setNeedsSetup] = useState<
    Partial<Record<IndicatorSection, boolean>>
  >({});
  // What Set up ticketd ticks from. The command line and the skills are the
  // same readings as the nav dots; the first agent update is read apart.
  const [cli, setCli] = useState<CliStatus | null>(null);
  const [skills, setSkills] = useState<AgentSkill[] | null>(null);
  const [agentUpdate, setAgentUpdate] = useState<
    AgentUpdate | null | undefined
  >(undefined);
  // The newest reading of each wins: the native checks answer in any order.
  const latest = useRef({ cli: 0, skills: 0 });
  const chats = useChatClient();

  useEffect(() => {
    if (lazy) return;
    let current = true;
    const load = () => {
      void loadSettingsLazy()
        .then((module) => {
          if (current) setLazy(module);
        })
        .catch(() => {});
    };
    if (active) {
      load();
      return () => {
        current = false;
      };
    }
    const cancelDeferred = deferAfterFirstFrame(load);
    return () => {
      current = false;
      cancelDeferred();
    };
  }, [active, lazy]);

  const refreshIndicators = useCallback(
    (section?: SettingsRead, options?: { refreshPath?: boolean }) => {
      const set = (key: IndicatorSection, value: boolean | undefined) =>
        setNeedsSetup((current) => {
          if (
            current[key] === value &&
            (value !== undefined || !(key in current))
          )
            return current;
          const next = { ...current };
          if (value === undefined) delete next[key];
          else next[key] = value;
          return next;
        });
      const reads = (key: SettingsRead) =>
        section === undefined || section === key;
      if (reads("command-line")) {
        const mine = ++latest.current.cli;
        void cliClient.check(options?.refreshPath).then(
          (status) => {
            if (mine !== latest.current.cli) return;
            setCli(status);
            set("command-line", cliNeedsSetup(status));
          },
          () => {
            if (mine !== latest.current.cli) return;
            setCli(null);
            set("command-line", undefined);
          },
        );
      }
      if (reads("agent-skills")) {
        const mine = ++latest.current.skills;
        void agentSkillsClient.list().then(
          (agents) => {
            if (mine !== latest.current.skills) return;
            setSkills(agents);
            set("agent-skills", skillsNeedSetup(agents));
          },
          () => {
            if (mine !== latest.current.skills) return;
            setSkills(null);
            set("agent-skills", undefined);
          },
        );
      }
      if (reads("agent-update"))
        void (async () => {
          try {
            setAgentUpdate(await client.firstAgentUpdate());
          } catch {
            // Unread: the step stays unticked and the next reading tries again.
          }
        })();
      if (reads("agents")) {
        void loadSettingsLazy()
          .then((mod) => mod.harnessStore(chats).refresh())
          .catch(() => {});
      }
    },
    [chats],
  );
  // The dot follows every answer to the agents' check, whoever asked: the
  // sidebar at startup, the page's Check again, or the window regaining focus.
  useEffect(() => {
    if (!lazy) return;
    const store = lazy.harnessStore(chats);
    const follow = () => {
      const checks = store.getChecks();
      setNeedsSetup((current) => {
        if (checks.phase === "idle" || checks.phase === "failed") {
          if (!("agents" in current)) return current;
          const next = { ...current };
          delete next.agents;
          return next;
        }
        if (checks.harnesses.length) {
          const nextValue = chatNeedsSetup([...checks.harnesses]);
          if (current.agents === nextValue) return current;
          return { ...current, agents: nextValue };
        }
        return current;
      });
    };
    follow();
    return store.subscribe(follow);
  }, [chats, lazy]);
  // Read once at startup (deferred past Frame 1 when Settings is closed), so the
  // nav shows its dots on Settings' first frame instead of popping them in, then
  // again each time Settings opens. A reading keeps the last result until the
  // new one arrives. Pages refresh after they change something.
  const read = useRef(false);
  useEffect(() => {
    if (!active && read.current) return;
    if (active) {
      read.current = true;
      refreshIndicators();
      return;
    }
    return deferAfterFirstFrame(() => {
      if (read.current) return;
      read.current = true;
      refreshIndicators();
    });
  }, [active, refreshIndicators]);
  // An agent that writes an update changes the Workspace: look again for the
  // first one until it is found. A person who runs one in a terminal and comes
  // back also changed the command line and the skills.
  useOnWorkspaceChange(
    () => refreshIndicators("agent-update"),
    agentUpdate === null,
  );
  useEffect(() => {
    if (!active) return;
    const onFocus = () => {
      refreshIndicators("command-line");
      refreshIndicators("agent-skills");
      refreshIndicators("agent-update");
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [active, refreshIndicators]);

  const sources = useSources();
  const { status: sync } = useSyncStatus();
  const notifications = useNotificationPermission();
  const setup = useMemo(
    () =>
      deriveSetup({
        cli,
        skills,
        agentUpdate,
        sources: sources.loading ? null : sources.entries,
        github: sources.github,
        sync,
        notifications,
      }),
    [
      cli,
      skills,
      agentUpdate,
      sources.loading,
      sources.entries,
      sources.github,
      sync,
      notifications,
    ],
  );
  const firstNeed = pageNeedingYou(useNeedsFrom(needsSetup));
  useEffect(() => {
    if (needsPageRef) needsPageRef.current = firstNeed;
  }, [needsPageRef, firstNeed]);
  // Once every step has been ticked, the checklist is finished for good.
  const { setupHidden, setupFinished } = usePreferences();
  useEffect(() => {
    if (setup?.complete && !setupFinished) setPreference("setupFinished", true);
  }, [setup?.complete, setupFinished]);
  // The row leaves the sidebar when Settings is closed after finishing, not
  // under the person's eyes: whether it was finished or hidden is read as Settings opens.
  const [wasActive, setWasActive] = useState(active);
  const [finishedOnOpen, setFinishedOnOpen] = useState(setupFinished);
  const [hiddenOnOpen, setHiddenOnOpen] = useState(setupHidden);
  if (active !== wasActive) {
    setWasActive(active);
    if (active) {
      setFinishedOnOpen(setupFinished);
      setHiddenOnOpen(setupHidden);
    }
  }
  // Hiding it works the same way: the sidebar does not jump under the person.
  const setupRow = !hiddenOnOpen && !finishedOnOpen;
  const hideSetup = useCallback(() => setPreference("setupHidden", true), []);
  const browserSupported = useBrowserSupported();

  const value = useMemo(
    () => ({
      query,
      setQuery,
      openPage: onOpenPage,
      openSetting,
      target,
      clearTarget,
      needsSetup,
      agentSkills: skills,
      refreshIndicators,
      setup,
      setupRow,
      hideSetup,
      navOpen,
      setNavOpen,
      browserSupported,
    }),
    [
      query,
      onOpenPage,
      openSetting,
      target,
      clearTarget,
      needsSetup,
      skills,
      refreshIndicators,
      setup,
      setupRow,
      hideSetup,
      navOpen,
      browserSupported,
    ],
  );
  return (
    <SettingsStateContext.Provider value={value}>
      {children}
    </SettingsStateContext.Provider>
  );
}
