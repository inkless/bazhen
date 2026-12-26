import { useAppBindings } from "./AppKeys.tsx";
import { type AppAction, chordFor } from "./table.ts";

/** The key hint a button that does an action shows: its first key now, when it has one. */
export function useHintFor() {
  const { keys } = useAppBindings();
  return (action: AppAction) => {
    const kbd = chordFor(action, keys);
    return kbd === undefined ? {} : { kbd };
  };
}
