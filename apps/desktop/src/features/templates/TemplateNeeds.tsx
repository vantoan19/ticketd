import { useContext } from "react";
import { Button } from "@/components/ui/button";
import { SettingsNavigation } from "@/lib/settings-navigation";
import type { TemplatePreview } from "./api";
import "./templates.css";

const words = new Intl.ListFormat("en");

const APPS: Record<string, string> = {
  "claude-code": "Claude Code",
  codex: "Codex",
  antigravity: "Antigravity",
};

/**
 * What the Agents of a template use that isn't ready here, and who can't use
 * it until it is. For the dialog before adding and the page after it.
 */
export function TemplateNeeds({ needs }: { needs: TemplatePreview["needs"] }) {
  const settings = useContext(SettingsNavigation);
  return needs?.map(({ kind, name, agents, checked }) => {
    const shown = kind === "app" ? (APPS[name] ?? name) : name;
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
