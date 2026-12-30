import { configure } from "@testing-library/react";
import { domMax } from "motion/react";
import { afterEach } from "vitest";
import * as contextMenuModule from "@/components/ui/context-menu";
import { placeBesideRow } from "@/components/ui/context-menu-anchor";
import { MenuPartsProvider } from "@/components/ui/menu-parts";
import { setSyncMotionFeatures } from "@/components/ui/motion-loader";
import { resetOverlayObserverForTests } from "@/components/ui/tooltip-overlay-observer";
import { clearDiagramCache } from "@/features/markdown/mermaid-cache";
import { clearTrashedDocumentCache } from "@/features/markdown/trashed-document-cache";
import { clearMainObjectViewMemory } from "@/features/tabs/record-tab-navigation";
import {
  createContextParts,
  setSyncContextMenuRuntime,
} from "@/components/ui/context-menu-runtime";
import { registerExtendedGlyphs } from "@/lib/desktop-glyph";
import { extendedDrawings } from "@/lib/desktop-glyph-extended";

setSyncMotionFeatures(domMax);
setSyncContextMenuRuntime({
  ContextMenu: contextMenuModule.ContextMenu,
  ContextMenuTrigger: contextMenuModule.ContextMenuTrigger,
  ContextMenuContent: contextMenuModule.ContextMenuContent,
  contextParts: createContextParts(contextMenuModule),
  placeBesideRow,
  MenuPartsProvider,
});
registerExtendedGlyphs(extendedDrawings);

afterEach(() => {
  clearMainObjectViewMemory();
  resetOverlayObserverForTests();
  clearTrashedDocumentCache();
  clearDiagramCache();
});

// How long `findBy…` and `waitFor` wait is only a guard against a hang. The default one
// second is too short when every test file starts at once on a busy machine.
configure({ asyncUtilTimeout: 30_000 });

// jsdom doesn't implement native dialog methods. Keep the open attribute in sync.
if (
  typeof HTMLDialogElement !== "undefined" &&
  !HTMLDialogElement.prototype.showModal
) {
  HTMLDialogElement.prototype.show = HTMLDialogElement.prototype.showModal =
    function (this: HTMLDialogElement) {
      this.open = true;
    };
  HTMLDialogElement.prototype.close = function (this: HTMLDialogElement) {
    this.open = false;
  };
}

// jsdom lays nothing out, and CodeMirror measures text ranges after it draws.
if (typeof Range !== "undefined") {
  Range.prototype.getClientRects ??= () => [] as unknown as DOMRectList;
}

// jsdom has no matchMedia; pages that follow the system theme read it. Light unless a test stubs it.
if (typeof window !== "undefined" && !window.matchMedia) {
  window.matchMedia = ((query: string) => ({
    matches: false,
    media: query,
    onchange: null,
    addEventListener: () => {},
    removeEventListener: () => {},
    addListener: () => {},
    removeListener: () => {},
    dispatchEvent: () => false,
  })) as unknown as typeof window.matchMedia;
}
