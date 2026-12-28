import { useEffect } from "react";
import { useHost } from "../host/hooks.ts";
import { useThemeChoice, useThemeFollowed } from "../subjects/theme.ts";

/** Says the page's ground to what draws around it: Safari's bar, and the desktop app's window. */
function sayGround() {
  const said = document.querySelector<HTMLMetaElement>('meta[name="theme-color"]');
  if (said !== null) said.content = getComputedStyle(document.body).backgroundColor;
}

/**
 * Has the page follow the theme, and terminals look as the page in use does while the theme is the
 * system's: a page opened, shown, focused, touched or typed in, or shown as its device turns dark
 * or light. One that only stays open changes nothing, so two devices don't take turns.
 */
export function PageTheme(): null {
  const host = useHost();
  const { choice } = useThemeChoice();
  const isTold = useThemeFollowed();
  useEffect(() => {
    sayGround();
    const stop = choice.subscribe(sayGround);
    const dark = window.matchMedia("(prefers-color-scheme: dark)");
    dark.addEventListener("change", sayGround);
    return () => {
      stop();
      dark.removeEventListener("change", sayGround);
    };
  }, [choice]);
  useEffect(() => {
    if (!isTold) return undefined;
    const used = () => {
      if (host.shown()) choice.used();
    };
    used();
    const dark = window.matchMedia("(prefers-color-scheme: dark)");
    dark.addEventListener("change", used);
    const unwatch = host.onShown(used);
    window.addEventListener("focus", used);
    // Before a terminal or a menu that keeps the event to itself.
    window.addEventListener("pointerdown", used, { capture: true });
    window.addEventListener("keydown", used, { capture: true });
    return () => {
      dark.removeEventListener("change", used);
      unwatch();
      window.removeEventListener("focus", used);
      window.removeEventListener("pointerdown", used, { capture: true });
      window.removeEventListener("keydown", used, { capture: true });
    };
  }, [host, choice, isTold]);
  return null;
}
