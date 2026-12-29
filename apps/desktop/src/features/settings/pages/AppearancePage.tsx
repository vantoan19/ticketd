import { useState } from "react";
import {
  setPreference,
  useSystemDark,
  usePreferences,
  type OpenTicketsPreference,
} from "@/lib/preferences";
import { ChoiceTile, ChoiceTiles } from "@/components/ui/choice-tiles";
import { FailureAlert } from "@/components/ui/failure-alert";
import { sectionMeta } from "@/features/settings/settings-sections";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import "@/features/settings/pages/appearance.css";

type Resolved = "light" | "dark";

/** A token-scoped Board window; System shows its light and dark halves together. */
function MiniWindow({ theme }: { theme: Resolved }) {
  return (
    <span className="mgmt-mini-window" data-theme-preview={theme}>
      <span className="mgmt-mini-toolbar">
        <i />
        <i />
        <i />
        <b />
      </span>
      <span className="mgmt-mini-content">
        <span className="mgmt-mini-sidebar">
          <b />
          <i />
          <i />
          <i />
          <br />
          <i />
          <i />
        </span>
        <span className="mgmt-mini-board">
          {[3, 2, 2].map((cards, lane) => (
            <span key={lane} className="mgmt-mini-lane">
              <b />
              {Array.from({ length: cards }, (_, card) => (
                <span key={card} className="mgmt-mini-card">
                  <i />
                  <i />
                </span>
              ))}
            </span>
          ))}
        </span>
      </span>
    </span>
  );
}

function ThemeMini({ theme }: { theme: "system" | Resolved }) {
  return (
    <span className="mgmt-theme-preview" aria-hidden="true">
      <span
        className="mgmt-theme-art"
        data-system={theme === "system" || undefined}
      >
        <MiniWindow theme={theme === "system" ? "light" : theme} />
        {theme === "system" && <MiniWindow theme="dark" />}
      </span>
    </span>
  );
}

/** A window with a ticket beside its list, or across its whole width. */
function LayoutMini({ layout }: { layout: OpenTicketsPreference }) {
  return (
    <span
      className="mgmt-ticket-preview"
      data-layout={layout}
      aria-hidden="true"
    >
      <span className="mgmt-mini-toolbar">
        <i />
        <i />
        <i />
        <b />
      </span>
      <span className="mgmt-mini-content">
        {layout === "split" && (
          <span className="mgmt-mini-ticket-list">
            <b />
            <i />
            <i />
            <i />
          </span>
        )}
        <span className="mgmt-mini-ticket-body">
          <b />
          <i />
          <i />
          <i />
        </span>
      </span>
    </span>
  );
}

export function AppearancePage() {
  const { theme, openTickets } = usePreferences();
  const systemDark = useSystemDark();
  // A choice that was not saved, shown under the group it belongs to.
  const [failure, setFailure] = useState<{
    group: "theme" | "open";
    what: string;
  } | null>(null);
  const report = (saved: boolean, group: "theme" | "open", what: string) =>
    setFailure(saved ? null : { group, what });
  const failed = (group: "theme" | "open") =>
    failure?.group === group && (
      <FailureAlert
        size="compact"
        className="mt-3"
        failure={{
          code: "failed",
          title: `Couldn't save ${failure.what}`,
          sentence: "The previous choice stays.",
          action: null,
          details: "",
        }}
      />
    );
  return (
    <SettingsPage {...sectionMeta("appearance")}>
      <SettingsSection
        title="Theme"
        caption={`System follows your operating system${systemDark === null ? "." : systemDark ? ", and is dark right now." : ", and is light right now."}`}
      >
        <div className="mgmt-theme-tiles">
          <ChoiceTiles
            aria-label="Theme"
            variant="preview"
            columns={3}
            value={theme}
            onValueChange={(value) =>
              report(
                setPreference("theme", value as "system" | Resolved),
                "theme",
                "the theme",
              )
            }
          >
            <ChoiceTile
              value="system"
              title="System"
              preview={<ThemeMini theme="system" />}
            />
            <ChoiceTile
              value="light"
              title="Light"
              preview={<ThemeMini theme="light" />}
            />
            <ChoiceTile
              value="dark"
              title="Dark"
              preview={<ThemeMini theme="dark" />}
            />
          </ChoiceTiles>
        </div>
        {failed("theme")}
      </SettingsSection>
      <SettingsSection
        title="Open tickets"
        caption="Applies the next time you open a ticket from a list."
      >
        <div className="layout-pictures pic-choices">
          <ChoiceTiles
            aria-label="Open tickets"
            variant="preview"
            columns={3}
            value={openTickets}
            onValueChange={(value) =>
              report(
                setPreference("openTickets", value as OpenTicketsPreference),
                "open",
                "the Open tickets choice",
              )
            }
          >
            <ChoiceTile
              value="split"
              title="Beside the list"
              description="J and K move between tickets."
              preview={
                <span className="pic-stage">
                  <LayoutMini layout="split" />
                </span>
              }
            />
            <ChoiceTile
              value="expanded"
              title="Full width"
              description="Press Esc to return to the list."
              preview={
                <span className="pic-stage">
                  <LayoutMini layout="expanded" />
                </span>
              }
            />
          </ChoiceTiles>
        </div>
        {failed("open")}
      </SettingsSection>
    </SettingsPage>
  );
}
