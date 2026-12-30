import { useEffect, useState } from "react";
import { SearchX } from "@/features/settings/icons";
import { EmptyState } from "@/components/ui/empty-state";
import { Button } from "@/components/ui/button";
import { Kbd, KeyChords } from "@/components/ui/kbd";
import { SearchInput } from "@/components/ui/search-input";
import {
  defaultQuickCaptureClient,
  shortcutTokens,
} from "@/features/quick-capture/client";
import { modifierKeyLabel } from "@/lib/platform";
import { useWaitingDelay } from "@/lib/waiting";
import { emptyCopy } from "@/lib/empty-copy-views";
import {
  SCOPE_CAPTIONS,
  SHORTCUTS,
  SHORTCUT_SCOPES,
  type Shortcut,
  type ShortcutScope,
} from "@/lib/shortcuts-catalog";
import { shortcutKeys, spokenKeys } from "@/lib/shortcuts";
import { sectionMeta } from "@/features/settings/settings-sections";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import "@/features/settings/pages/shortcuts-page.css";

function matches(shortcut: Shortcut, query: string) {
  return [
    shortcut.label,
    shortcut.note ?? "",
    spokenKeys(shortcutKeys(shortcut), undefined, shortcut.sequences),
    shortcut.scope,
  ]
    .join(" ")
    .toLowerCase()
    .includes(query);
}

/** Every key that works, from the one registry in `lib/shortcuts.ts`. */
export function KeyboardShortcutsPage() {
  const [query, setQuery] = useState("");
  const needle = query.trim().toLowerCase();
  const macos = modifierKeyLabel() === "⌘";
  const [quickCaptureState, setQuickCaptureState] = useState<
    | { kind: "loading" }
    | { kind: "loaded"; shortcut: string | null }
    | { kind: "error" }
  >({ kind: "loading" });
  const waitingQuickCapture = useWaitingDelay(
    quickCaptureState.kind === "loading",
  );
  useEffect(() => {
    let live = true;
    void defaultQuickCaptureClient
      .settings()
      .then((prefs) => {
        if (live) {
          setQuickCaptureState({ kind: "loaded", shortcut: prefs.shortcut });
        }
      })
      .catch(() => {
        if (live) setQuickCaptureState({ kind: "error" });
      });
    return () => {
      live = false;
    };
  }, []);
  const quickCaptureShortcut =
    quickCaptureState.kind === "loaded" ? quickCaptureState.shortcut : null;
  const quickCaptureSearchLabel =
    quickCaptureState.kind === "loaded"
      ? (quickCaptureState.shortcut ?? "Off")
      : quickCaptureState.kind === "error"
        ? "Unavailable"
        : "";
  const quickCaptureMatches =
    !needle ||
    [
      "Open Quick Capture",
      "Works from any application. Configure in Preferences › Quick capture.",
      quickCaptureSearchLabel,
      "Everywhere",
    ]
      .join(" ")
      .toLowerCase()
      .includes(needle);
  const visible = SHORTCUT_SCOPES.map((scope: ShortcutScope) => ({
    scope,
    shortcuts: (SHORTCUTS as readonly Shortcut[]).filter(
      (item) => item.scope === scope && (!needle || matches(item, needle)),
    ),
    includeQuickCapture: scope === "Everywhere" && quickCaptureMatches,
  })).filter(
    (group) => group.shortcuts.length > 0 || group.includeQuickCapture,
  );
  const quickCaptureTokens = quickCaptureShortcut
    ? shortcutTokens(quickCaptureShortcut, macos)
    : [];
  const none = emptyCopy("settings-shortcuts-search", { query: query.trim() });
  return (
    <SettingsPage {...sectionMeta("keyboard-shortcuts")}>
      <div className="shortcut-filter">
        <SearchInput
          size="default"
          fill
          aria-label="Filter shortcuts"
          placeholder="Search shortcuts…"
          value={query}
          onValueChange={setQuery}
        />
      </div>
      {visible.map((group) => (
        <SettingsSection
          key={group.scope}
          title={group.scope}
          caption={SCOPE_CAPTIONS[group.scope]}
        >
          <SettingsList>
            {group.includeQuickCapture && (
              <SettingsRow
                key="quick-capture-global"
                tight
                title="Open Quick Capture"
                description="Works from any application. Configure in Preferences › Quick capture."
                trailing={
                  <span className="shortcut-keys">
                    {quickCaptureState.kind === "loading" ? (
                      waitingQuickCapture ? (
                        <span className="text-muted-foreground">Loading…</span>
                      ) : null
                    ) : quickCaptureState.kind === "error" ? (
                      <span className="text-muted-foreground">Unavailable</span>
                    ) : quickCaptureTokens.length > 0 ? (
                      <span className="ui-kbd-group">
                        {quickCaptureTokens.map((token) => (
                          <Kbd key={token}>{token}</Kbd>
                        ))}
                      </span>
                    ) : (
                      <span className="text-muted-foreground">Off</span>
                    )}
                  </span>
                }
              />
            )}
            {group.shortcuts.map((item) => (
              <SettingsRow
                key={item.id}
                tight
                title={item.label}
                {...(item.note ? { description: item.note } : {})}
                trailing={
                  <span className="shortcut-keys">
                    <KeyChords
                      keys={item.shown ?? shortcutKeys(item)}
                      spoken={shortcutKeys(item)}
                      sequences={item.sequences}
                    />
                  </span>
                }
              />
            ))}
          </SettingsList>
        </SettingsSection>
      ))}
      {visible.length === 0 && (
        <div className="shortcut-none">
          <EmptyState
            role="status"
            icon={<SearchX />}
            title={none.title}
            description={none.sentence}
            action={
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => setQuery("")}
              >
                Clear search
              </Button>
            }
          />
        </div>
      )}
    </SettingsPage>
  );
}
