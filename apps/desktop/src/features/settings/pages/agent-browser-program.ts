/** What the Settings say about the browser that ticketd runs for agents. */
import type { AgentBrowserSettings } from "@/lib/api/agent-browser-settings";

export type Program = AgentBrowserSettings["program"];

export const megabytes = (bytes: number) => Math.floor(bytes / 1_000_000);
export const named = (program: Program) =>
  `Chromium ${program.version.split(".")[0]}`;

/** What the switch's line says: that turning it on downloads, while nothing was fetched yet. */
export function switchDescription({ on, program }: AgentBrowserSettings) {
  const { state } = program.state;
  const sites = "Only for sites you allow.";
  if (on || state === "ready" || state === "checking") return sites;
  return `${sites} Turning it on downloads a browser from Google (${Math.round(program.size / 1_000_000)} MB).`;
}

/** What a screen reader hears when the state changes. The same for every megabyte of a download. */
export function announcement(program: Program) {
  const { state } = program;
  switch (state.state) {
    case "ready":
      return `${named(program)} is ready`;
    case "downloading":
      return `Downloading ${named(program)}`;
    case "checking":
      return `Checking ${named(program)}`;
    case "failed":
      return state.why;
    case "missing":
      return `${named(program)} is not downloaded`;
  }
}
