import { useEffect, useRef } from "react";
import { navigate } from "./router.tsx";
import { useToast } from "./toasts.tsx";

/**
 * Says once, in a toast that leads to Settings, which stored settings can't be used. It stays until
 * it is closed, or none of `problems` is left.
 */
export function useSettingsProblemsToast(problems: readonly string[]): void {
  const { show, close } = useToast();
  const said = useRef<string | null>(null);
  useEffect(() => {
    if (problems.length === 0) {
      if (said.current !== null) close(said.current);
      return;
    }
    said.current ??= show("Some settings on this device can't be used.", {
      detail: problems.map((problem) => `${problem}.`).join(" "),
      failure: true,
      action: { label: "Settings", onAction: () => navigate({ name: "settings" }) },
    });
  }, [problems, show, close]);
}
