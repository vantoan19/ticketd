import { useEffect, useRef } from "react";
import {
  ArrowLeft,
  ListChecks,
  X,
  type SettingsIcon,
} from "@/features/settings/icons";
import { IconButton } from "@/components/ui/icon-button";
import { Kbd } from "@/components/ui/kbd";
import { modifierKeyLabel } from "@/lib/platform";
import { SearchInput } from "@/components/ui/search-input";
import { Glide } from "@/components/ui/motion";
import {
  Sheet,
  SheetClose,
  SheetContent,
  SheetDescription,
  SheetTitle,
} from "@/components/ui/sheet";
import { Tooltip } from "@/components/ui/tooltip";
import { StatusDot, type StatusDotTone } from "@/components/ui/status-dot";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import { useIsMobile } from "@/hooks/use-mobile";
import { browserClient, useBrowserSupported } from "@/lib/api/browser";
import {
  SEARCH_INPUT_ID,
  SETTINGS_GROUPS,
  SETTINGS_SECTIONS,
  agentPageId,
  isSettingsSectionAvailable,
  navSectionOf,
  resolveSettingsPage,
  type LegacySettingsPageId,
  type SettingsGroup,
  type SettingsPageId,
} from "@/features/settings/settings-sections";
import { useSettingsState } from "@/features/settings/use-settings-state";
import { SettingsSearchResults } from "@/features/settings/pages/SearchPage";
import { SetupRing } from "@/features/setup/SetupRing";
import { useNeeds } from "@/features/settings/use-needs";
import "@/features/settings/settings.css";

interface NavItem {
  id: SettingsPageId;
  label: string;
  group: SettingsGroup;
  icon?: SettingsIcon;
  harness?: { id: string; markId?: string };
}

interface NavIndicator {
  label: string;
  tone: StatusDotTone;
}

/**
 * The nav's items and the dot each carries. A dot says the page needs the
 * person (the one `useNeeds` model the sidebar's status line reads too), and
 * the page says the same words in its own StatusLabel. Healthy pages carry none.
 */
function useSettingsNavItems(browserSupported: boolean) {
  const needs = useNeeds();
  const harnesses = useHarnessCatalog();
  // Set up ticketd has a row of its own above the groups (see SettingsNav).
  const agentPages: NavItem[] = harnesses.map((harness) => ({
    id: agentPageId(harness.id),
    label: harness.name,
    group: "AI",
    harness: { id: harness.id, markId: harness.mark_id },
  }));
  const items: NavItem[] = SETTINGS_SECTIONS.filter(
    (section) =>
      section.id !== "setup" &&
      isSettingsSectionAvailable(section.id, { browserSupported }),
  ).flatMap<NavItem>((section) =>
    section.id === "agents" ? [section, ...agentPages] : [section],
  );
  const indicator = (id: SettingsPageId): NavIndicator | null => {
    const need = needs.find((candidate) => candidate.page === id);
    if (!need) return null;
    return {
      label: need.mark,
      tone:
        need.kind === "update"
          ? "unread"
          : need.kind === "logging"
            ? "neutral"
            : "attention",
    };
  };
  return { items, indicator };
}

/**
 * Takes the workspace sidebar's place while Settings is open. Below 768px the
 * same nav opens as the navigation sheet, from the page trigger in the panel
 * bar, like the workspace's own navigation.
 */
export function SettingsNav({
  onBack,
  resolveReturnFocus,
  origin = "tickets",
  selected: chosen = "appearance",
  onSelect,
}: {
  onBack: () => void;
  resolveReturnFocus?: () => HTMLElement | null;
  /** Where Back returns, by name ("tickets", "Files"): shell SH-21. */
  origin?: string;
  /** The open page, under its current or an old name; a connection selects Ticket sources. */
  selected?: SettingsPageId | LegacySettingsPageId;
  onSelect?: (page: SettingsPageId) => void;
}) {
  const {
    query,
    setQuery,
    navOpen = false,
    setNavOpen = () => {},
    reopenPage,
    setup,
    setupRow,
    browserSupported: contextBrowserSupported,
  } = useSettingsState();
  const detectedBrowserSupported = useBrowserSupported(
    browserClient,
    contextBrowserSupported === undefined,
  );
  const browserSupported = contextBrowserSupported ?? detectedBrowserSupported;
  const { items: allItems, indicator: ownIndicator } =
    useSettingsNavItems(browserSupported);
  const page = resolveSettingsPage(chosen, { browserSupported });
  const inChatApps = page === "agents" || page.startsWith("agent:");
  const items = inChatApps
    ? allItems
    : allItems.filter((item) => !item.harness);
  const indicator = (id: SettingsPageId) =>
    ownIndicator(id) ??
    (id === "agents" && !inChatApps
      ? (allItems
          .map((item) => (item.harness ? ownIndicator(item.id) : null))
          .find(Boolean) ?? null)
      : null);
  const selected = items.some((item) => item.id === page)
    ? page
    : navSectionOf(page);
  // Clearing the field returns to the page the search came from.
  const cameFrom = useRef<SettingsPageId>("appearance");
  useEffect(() => {
    if (page !== "search") cameFrom.current = page;
  }, [page]);
  const mobile = useIsMobile();
  useEffect(() => {
    if (!mobile && navOpen) setNavOpen(false);
  }, [mobile, navOpen, setNavOpen]);
  const open = (next: SettingsPageId) => {
    setNavOpen(false);
    if (next === page) reopenPage?.();
    onSelect?.(next);
  };
  const changeQuery = (value: string) => {
    setQuery(value);
    if (value.trim() && page !== "search") onSelect?.("search");
    else if (!value.trim() && page === "search") onSelect?.(cameFrom.current);
  };
  // A short window scrolls the list: keep the open page's row in sight.
  const list = useRef<HTMLElement>(null);
  useEffect(() => {
    const nav = list.current;
    const row = nav?.querySelector('[aria-current="page"]');
    if (!nav || !row) return;
    // Only a row out of sight moves the list: one near the edge stays put.
    const box = nav.getBoundingClientRect();
    const { top, bottom } = row.getBoundingClientRect();
    if (top < box.top || bottom > box.bottom)
      row.scrollIntoView?.({ block: "nearest" });
  }, [selected]);
  // The chord SettingsView listens for.
  const shortcutLabel = modifierKeyLabel() === "⌘" ? "⌘F" : "Ctrl+F";
  const sheetSearch = mobile && page === "search" && !!query.trim();
  const content = (
    <>
      <div className="settings-nav-heading">
        <button
          type="button"
          className="settings-back"
          data-responsive-navigation="settings-back"
          onClick={() => {
            setNavOpen(false);
            onBack();
          }}
        >
          <ArrowLeft size={16} aria-hidden="true" />
          <Tooltip content={`Back to ${origin}`} overflowOnly>
            <span className="settings-nav-label">{`Back to ${origin}`}</span>
          </Tooltip>
        </button>
        {mobile && (
          <SheetClose asChild>
            <IconButton label="Close settings navigation" tooltipSide="bottom">
              <X aria-hidden="true" />
            </IconButton>
          </SheetClose>
        )}
      </div>
      <div className="settings-nav-search">
        <SearchInput
          id={SEARCH_INPUT_ID}
          data-responsive-navigation="settings-search"
          fill
          clearIconSize={16}
          aria-label="Search settings"
          placeholder="Search settings"
          value={query}
          onValueChange={changeQuery}
        />
        {!query && !mobile && (
          <span aria-hidden="true" className="settings-nav-search-key">
            <Kbd>{shortcutLabel}</Kbd>
          </span>
        )}
      </div>
      {sheetSearch && <SettingsSearchResults />}
      <nav ref={list} aria-label="Settings sections" hidden={sheetSearch}>
        {setup && setupRow && (
          <div role="group" aria-label="Setup">
            <ul>
              <li>
                <button
                  type="button"
                  className="settings-nav-row settings-setup-row"
                  data-responsive-navigation="settings-section:setup"
                  aria-current={selected === "setup" ? "page" : undefined}
                  onClick={() => open("setup")}
                >
                  {selected === "setup" && <Glide id="settings-nav" />}
                  <ListChecks size={16} aria-hidden="true" />
                  <span className="settings-nav-label">
                    Set up ticketd
                  </span>{" "}
                  <span className="settings-setup-count">
                    <SetupRing done={setup.done} total={setup.steps.length} />
                    {`${setup.done} of ${setup.steps.length}`}
                  </span>
                </button>
              </li>
            </ul>
          </div>
        )}
        {SETTINGS_GROUPS.map((group) => {
          const sections = items.filter((item) => item.group === group);
          if (sections.length === 0) return null;
          return (
            <div key={group} role="group" aria-label={group}>
              <p className="settings-nav-heading" aria-hidden="true">
                {group}
              </p>
              <ul>
                {sections.map((item) => {
                  const dot = indicator(item.id);
                  return (
                    <li key={item.id}>
                      <button
                        type="button"
                        className="settings-nav-row"
                        data-responsive-navigation={`settings-section:${item.id}`}
                        aria-current={selected === item.id ? "page" : undefined}
                        onClick={() => open(item.id)}
                      >
                        {selected === item.id && <Glide id="settings-nav" />}
                        {item.harness ? (
                          <HarnessMark
                            harness={item.harness.id}
                            markId={item.harness.markId}
                            name={item.label}
                            decorative
                          />
                        ) : (
                          item.icon && (
                            <item.icon size={16} aria-hidden="true" />
                          )
                        )}
                        <span className="settings-nav-label">{item.label}</span>
                        {dot && (
                          <Tooltip content={dot.label} side="right">
                            <span
                              role="img"
                              aria-label={dot.label}
                              className="settings-nav-dot"
                            >
                              <StatusDot tone={dot.tone} />
                            </span>
                          </Tooltip>
                        )}
                      </button>
                    </li>
                  );
                })}
              </ul>
            </div>
          );
        })}
      </nav>
    </>
  );
  if (mobile)
    return (
      <Sheet open={navOpen} onOpenChange={setNavOpen}>
        <SheetContent
          {...(resolveReturnFocus && { resolveReturnFocus })}
          side="left"
          showCloseButton={false}
          size="nav"
          aria-label="Settings"
          data-settings-nav-sheet=""
          onEscapeKeyDown={(event) => {
            if (!sheetSearch) return;
            event.preventDefault();
            event.stopPropagation();
            changeQuery("");
          }}
        >
          <SheetTitle className="sr-only">Settings</SheetTitle>
          <SheetDescription className="sr-only">
            Settings sections.
          </SheetDescription>
          <div className="settings-nav settings-nav-sheet">{content}</div>
        </SheetContent>
      </Sheet>
    );
  return (
    <aside className="settings-nav" aria-label="Settings">
      {content}
    </aside>
  );
}
