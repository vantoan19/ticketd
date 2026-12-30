import { readFileSync } from "node:fs";
import path from "node:path";
import { defineConfig, type Plugin } from "vitest/config";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

const ICON_SVG_OPEN =
  '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">';

function stripIconSvgWrapper(): Plugin {
  return {
    name: "strip-icon-svg-wrapper",
    enforce: "post",
    transform(code, id) {
      if (
        !id
          .replaceAll("\\", "/")
          .match(/\/assets\/icons\/svg\/[^/]+\.svg\?raw$/)
      ) {
        return null;
      }
      const match = code.match(/^export default ([\s\S]+?);?\s*$/);
      if (!match?.[1]) return null;
      let raw: unknown;
      try {
        raw = JSON.parse(match[1]);
      } catch {
        return null;
      }
      if (typeof raw !== "string") return null;
      const trimmed = raw.trimEnd();
      if (!trimmed.startsWith(ICON_SVG_OPEN) || !trimmed.endsWith("</svg>")) {
        return null;
      }
      const inner = trimmed.slice(ICON_SVG_OPEN.length, -"</svg>".length);
      return { code: `export default ${JSON.stringify(inner)};`, map: null };
    },
  };
}

const { version } = JSON.parse(
  readFileSync(path.resolve(import.meta.dirname, "package.json"), "utf8"),
) as { version: string };

const EAGER_LIB_API_RE =
  /\/src\/lib\/api\/(?:bridge-commands|bridge-failure|browser-support|changes|client|counts|describe-failure|github|github-pull-request-attention|inbox|lazy-schema|notifications|plans|project-status-ref|sources|ticket-tag-groups|validated-wire|workspace|workspace-id)\.ts$/;

const EAGER_LIB_EXCLUDED_RE =
  /\/src\/lib\/(?:CutoverNotice|app-version|desktop-glyph-extended|draft-recovery\.tsx|empty-copy-views|error-report|icons|issue-url|limits|navigator|paths|record-link|recovery-screen|reveal|s3-api|search-match|shortcuts-catalog|support-links|sync-review-api|upgrade-screen|width-queries|workspace-location|worktree-name|api\/|workspace-reads\/(?:attachment-reads|testing|test-support|fake-signal))/;

const EAGER_UI_RE =
  /\/src\/components\/(?:layout\/(?!SidebarMenus\.tsx)|ui\/(?:badge|button|context-menu-runtime|context-menu-target|count|desktop-icon|empty-state|enter|failure-alert|highlight-group|icon-button|item|kbd|list-header|motion|motion-loader|overlay-boundary|page-leave|pager|popover|row-motion|sidebar|spinner|status-dot|status-line|tooltip|tooltip-overlay-observer|use-closing-overlay-ref|use-copy|use-focus-return|use-sidebar|use-status-line|waiting)\.(?:ts|tsx)$)/;

const EAGER_SHELL_RE =
  /\/src\/(?:app\/(?:PageZoomStatus|WorkspaceBand|WorkspaceNotice|lazy-view|navigation|page-commands|use-band-continuity|use-command-keys|use-context-menu-guard|use-history-keys|use-page-zoom|use-prepared-view|use-responsive-navigation-focus|workspace-messages)|features\/(?:chats\/(?:ChatFeatureWhileShown|ChatProvider|HarnessMark|SelectionAddToChat|SelectionContextMenu|chat-contexts|chat-overview|chat-presentation-visible|chat-status|client-core|draft-discard|editing-harness|harness-catalog|harness-store-bridge|host-client|quotes|selection-bar|selection-source|ticket-agents|ticket-chat|use-ticket-agents)|tickets\/(?:BoardUnlocks|DisplayMenu|InboxTriageProvider|LazyPickers|LazySplitTicketWorkspace|LazyTicketBoard|LazyTicketDetails|LazyTicketPage|RowTags|StatusIcon|TicketContextTarget|TicketDetailPane|TicketFilters|TicketLayoutAnchor|TicketList|TicketListPane|TicketRowsSkeleton|TicketTagPill|TicketWorkspaceView|activity-composer-request|agent-picking|board-columns|field-views|filters-menu|inbox-attention|inbox-attention-model|inbox-commands|inbox-review-restoration|inbox-triage-context|navigation|new-ticket-request|open-ticket\/(?:changed|use-ticket-record)|reading-place|reveal-after-layout|source-activity|status-icons|ticket-availability|ticket-board-scroll|ticket-groups|ticket-row|ticket-source|ticket-tag-display|tickets-place|use-inbox-action|use-inbox-attention|use-list-cascade|use-pane-motion|use-sticky-rows|useBulkEdit|useNarrowPane|useReminderNotifications|useTicketWorkspace)|tabs\/(?:LazyMainObjectTabsPanel|LazyRecordTabStage|MainObjectTabsProvider|main-object-tabs-context|native-tabs-shortcut|open-browser-tab|owner-ending|owner-ending-copy|owner-tabs|record-tab-extension|record-tab-navigation|tabs-storage|use-running-terminal-owners|browser\/AppWebLinkProvider|browser\/ScratchMoveHost)|plans\/(?:PlanProgress|PlanRowMenu|plan-progress-read)|projects\/(?:LazyProjectFormDialog|ProjectSidebarMenu|useProjectLifecycle)|sync\/(?:ExitDialog|SyncStatusProvider|sync-recovery-state|sync-status)|sync-status\/(?:SidebarSyncStatus|sync-status-summary)|settings\/(?:detailed-logging|settings-routes|settings-state|use-needs|sources\/(?:GithubMark|SourceIcon|source-rows))|updates\/(?:UpdatePrompt|UpdatesProvider|client|update-state)|backups\/(?:RestorePointsProvider|restore-points)|agents\/(?:SidebarAgents|client|reads-boot|route|use-agent-reads)|artifacts\/(?:SaveAsArtifactProvider|artifacts-place|save-as-artifact|chat\/pinned-tab|organize\/(?:ArtifactLinks|artifact-record))|attachments\/files-place|documents\/(?:documents-place|navigation)|automations\/(?:navigation|useAutomationNotifications)|quick-capture\/use-quick-capture-bridge|setup\/setup-actions|whiteboards\/(?:constants|use-note-link)|workflow\/navigation))\.(?:ts|tsx)$/;

function isEagerLib(id: string): boolean {
  const normalized = id.replaceAll("\\", "/");
  if (normalized.endsWith(".css")) return false;
  if (normalized.includes("/src/hooks/")) return true;
  if (EAGER_LIB_API_RE.test(normalized)) return true;
  if (
    normalized.includes("/src/lib/") &&
    !EAGER_LIB_EXCLUDED_RE.test(normalized)
  ) {
    return true;
  }
  return false;
}

export default defineConfig({
  define: { __APP_VERSION__: JSON.stringify(version) },
  plugins: [react(), tailwindcss(), stripIconSvgWrapper()],
  resolve: { alias: { "@": path.resolve(import.meta.dirname, "./src") } },
  build: {
    rolldownOptions: {
      output: {
        codeSplitting: {
          minSize: 16_384,
          groups: [
            {
              name: "boot-core",
              test: /\0?vite\/preload-helper|\/src\/lib\/(?:api\/window-boot|error-report)\.ts$/,
              priority: 45,
              minSize: 0,
            },
            {
              name: "vendor-react",
              test: /node_modules[\\/](?:react|react-dom|scheduler)[\\/]/,
              priority: 40,
              minSize: 0,
            },
            {
              name: "vendor-zod",
              test: /node_modules[\\/]zod[\\/]/,
              priority: 35,
              minSize: 0,
            },
            {
              name: "vendor-motion",
              test: /node_modules[\\/](?:motion|framer-motion)[\\/]/,
              priority: 32,
              minSize: 0,
              entriesAware: true,
            },
            {
              name: "vendor-radix",
              test: /node_modules[\\/](?:radix-ui|@radix-ui)[\\/]/,
              priority: 30,
              minSize: 0,
              entriesAware: true,
            },
            {
              name: "vendor-tauri",
              test: /node_modules[\\/]@tauri-apps[\\/]/,
              priority: 28,
              minSize: 0,
              entriesAware: true,
            },
            {
              name: "vendor-lucide",
              test: /node_modules[\\/]lucide-react[\\/]/,
              priority: 26,
              minSize: 0,
            },
            {
              name: "app-lib",
              test: isEagerLib,
              priority: 20,
              minSize: 0,
            },
            {
              name: "app-ui",
              test: (id) => {
                const normalized = id.replaceAll("\\", "/");
                return (
                  !normalized.endsWith(".css") && EAGER_UI_RE.test(normalized)
                );
              },
              priority: 18,
              minSize: 0,
            },
            {
              name: "app-shell",
              test: (id) => {
                const normalized = id.replaceAll("\\", "/");
                return (
                  !normalized.endsWith(".css") &&
                  EAGER_SHELL_RE.test(normalized)
                );
              },
              priority: 15,
              minSize: 0,
            },
          ],
        },
      },
    },
  },
  clearScreen: false,
  test: {
    // Timeouts only guard against a hang. The default five seconds is too close to how
    // long a whole-App test takes when every file starts at once on a busy machine, and
    // a test that times out keeps running into the ones after it.
    testTimeout: 60_000,
    hookTimeout: 60_000,
    setupFiles: ["./src/test/setup.ts"],
  },
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
});
