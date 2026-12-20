import {
  createContext,
  type ReactNode,
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { isApple } from "@bazhen/web-ui/keys.ts";
import type { AppAction } from "./actions.ts";
import { type AppKeyHandlers, appKeyHandlers, behindModal, listenForAppKeys } from "./listen.ts";
import { DEFAULT_BINDINGS } from "./table.ts";

const Handlers = createContext<AppKeyHandlers | null>(null);

/** The app's keys, for everything inside it: one listener, and the handlers its parts register. */
export function AppKeysProvider({ children }: { children: ReactNode }) {
  const [handlers] = useState(() => appKeyHandlers((problem) => console.error(problem)));
  useEffect(
    () =>
      listenForAppKeys(
        {
          window,
          activeElement: () => document.activeElement,
          modalOpen: () => behindModal(document.getElementById("root")),
        },
        handlers,
        () => DEFAULT_BINDINGS,
        isApple(navigator.userAgent),
      ),
    [handlers],
  );
  return <Handlers value={handlers}>{children}</Handlers>;
}

/**
 * Makes `handler` what `action`'s key does while this component is drawn; undefined while it has
 * nothing to do it to, which leaves the key unbound. Outside an `AppKeysProvider`, as in the
 * gallery, it does nothing.
 */
export function useAppKey(action: AppAction, handler: (() => void) | undefined): void {
  const handlers = useContext(Handlers);
  const latest = useRef(handler);
  useLayoutEffect(() => {
    latest.current = handler;
  });
  const bound = handler !== undefined;
  // Bound as the view that does it is committed, before it is painted: a key pressed once the view
  // shows always finds it.
  useLayoutEffect(() => {
    if (!bound || handlers === null) return undefined;
    return handlers.register(action, () => latest.current?.());
  }, [handlers, action, bound]);
}
