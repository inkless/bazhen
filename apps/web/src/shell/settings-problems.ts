import { useEffect, useRef } from "react";
import { useToast } from "./toasts.tsx";

/** Says once, in a toast that stays until it is closed, which stored settings can't be used. */
export function useSettingsProblemsToast(problems: readonly string[]): void {
  const { show } = useToast();
  const said = useRef(false);
  useEffect(() => {
    if (problems.length === 0 || said.current) return;
    said.current = true;
    show("Some settings on this device can't be used.", {
      detail: problems.map((problem) => `${problem}.`).join(" "),
      failure: true,
    });
  }, [problems, show]);
}
