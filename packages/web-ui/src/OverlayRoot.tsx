import type { ReactNode } from "react";
import { UNSAFE_PortalProvider } from "react-aria";

/**
 * Mounts every dialog, sheet, popover, menu and toast drawn inside it in the page's element
 * `container` names, rather than at the end of the body. That element sits beside the app's root,
 * so behind a modal React Aria hides the whole root, which is how the app reads that a modal is
 * open. Where the page has no such element, as in a story, they mount in the body: React Aria
 * draws an overlay whose container is missing nowhere at all.
 */
export function OverlayRoot({ container, children }: { container: string; children?: ReactNode }) {
  return (
    <UNSAFE_PortalProvider getContainer={() => document.getElementById(container) ?? document.body}>
      {children}
    </UNSAFE_PortalProvider>
  );
}
