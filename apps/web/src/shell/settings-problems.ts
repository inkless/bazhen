import { useEffect, useRef } from "react";
import { navigate } from "./router.tsx";
import { useToast } from "./toasts.tsx";

/**
 * Says which stored settings can't be used, in a toast that leads to Settings and lists only those
 * left as they are fixed. Once the person closes it, it stays closed.
 */
export function useSettingsProblemsToast(problems: readonly string[]): void {
  const { show, close } = useToast();
  const isDismissed = useRef(false);
  const detail = problems.map((problem) => `${problem}.`).join(" ");
  useEffect(() => {
    if (detail === "" || isDismissed.current) return undefined;
    let isReplaced = false;
    const key = show("Some settings on this device can't be used.", {
      detail,
      failure: true,
      action: { label: "Settings", onAction: () => navigate({ name: "settings" }) },
      onClose: () => {
        if (!isReplaced) isDismissed.current = true;
      },
    });
    return () => {
      isReplaced = true;
      close(key);
    };
  }, [detail, show, close]);
}
