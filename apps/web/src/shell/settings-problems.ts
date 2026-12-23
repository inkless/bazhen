import { useEffect, useRef } from "react";
import { SETTINGS_KEYS } from "../terminal/settings.ts";
import { navigate } from "./router.tsx";
import { useToast } from "./toasts.tsx";

/** Whether Settings has a field for the setting `problem` is of: all but the terminal keys. */
const isSetThere = (problem: string) => !problem.startsWith(`${SETTINGS_KEYS.keyMap}:`);

/**
 * Says which stored settings can't be used, in a toast that leads to Settings and lists only those
 * left as they are fixed. Once the person closes it, it stays closed.
 */
export function useSettingsProblemsToast(problems: readonly string[]): void {
  const { show, close } = useToast();
  const isDismissed = useRef(false);
  const leadsThere = problems.some(isSetThere);
  const detail = problems.map((problem) => `${problem}.`).join(" ");
  useEffect(() => {
    if (detail === "" || isDismissed.current) return undefined;
    let isReplaced = false;
    const key = show("Some settings on this device can't be used.", {
      detail,
      failure: true,
      action: leadsThere
        ? { label: "Settings", onAction: () => navigate({ name: "settings" }) }
        : undefined,
      onClose: () => {
        if (!isReplaced) isDismissed.current = true;
      },
    });
    return () => {
      isReplaced = true;
      close(key);
    };
  }, [detail, leadsThere, show, close]);
}
