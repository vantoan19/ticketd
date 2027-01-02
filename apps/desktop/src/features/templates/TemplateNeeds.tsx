import { useContext } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { ConnectorMark } from "@/features/settings/plugins/PluginsPicture";
import { SettingsNavigation } from "@/lib/settings-navigation";
import type { TemplatePreview } from "./api";
import { appName } from "./choice";
import "./templates.css";

const words = new Intl.ListFormat("en");

const SERVICE_IDS: Record<string, string> = {
  GitHub: "github",
  Linear: "linear",
  Notion: "notion",
  "Jira and Confluence": "atlassian",
};

/**
 * What the Agents of a template use that isn't ready here, and who can't use
 * it until it is. For the dialog before adding and the page after it.
 */
export function TemplateNeeds({ needs }: { needs: TemplatePreview["needs"] }) {
  const settings = useContext(SettingsNavigation);
  return needs?.map(({ kind, name, agents, checked }) => {
    const shown = kind === "app" ? appName(name) : name;
    const state =
      kind === "app"
        ? "isn’t set up on this computer"
        : checked
          ? "isn’t connected yet"
          : "may not be connected";
    const who = agents.length
      ? `${words.format(agents)} can’t use it until then. `
      : "";
    return (
      <div key={`${kind}:${name}`} className="tpl-need">
        {kind === "service" ? (
          <ConnectorMark id={SERVICE_IDS[name] ?? name} />
        ) : (
          <DesktopIcon name="Bot" />
        )}
        <p>
          Works with <b>{shown}</b>, which {state}. {who}Everything else works.
        </p>
        {kind === "service" && (
          <Button
            type="button"
            size="compact"
            variant="outline"
            onClick={() => settings?.("plugins")}
          >
            Open Plugins
          </Button>
        )}
      </div>
    );
  });
}
