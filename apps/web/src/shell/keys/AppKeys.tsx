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
import { type AppKeyHandlers, appKeyHandlers, behindModal, listenForAppKeys } from "./listen.ts";
import { type AppAction, DEFAULT_BINDINGS } from "./table.ts";

const Handlers = createContext<AppKeyHandlers | null>(null);

/**
 * The app's keys, for everything inside it: one listener, and the handlers its parts register, in
 * `handlers` if given, as a story gives them registered up front.
 */
export function AppKeysProvider({
  children,
  handlers: given,
}: {
  children: ReactNode;
  handlers?: AppKeyHandlers;
}) {
  const [handlers] = useState(() => given ?? appKeyHandlers((problem) => console.error(problem)));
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
 * What each action's key does right now, to do it from elsewhere, as Go to does; null outside an
 * `AppKeysProvider`, as in a story.
 */
export function useAppKeyHandlers(): AppKeyHandlers | null {
  return useContext(Handlers);
}

/**
 * Makes `handler` what `action`'s key does while this component is drawn; undefined while it has
 * nothing to do it to, which leaves the key unbound. `inModal` says it answers while a modal is
 * open, as the key that opened a sheet does to close it while that sheet is open. Outside an
 * `AppKeysProvider`, as in a story, it does nothing.
 */
export function useAppKey(
  action: AppAction,
  handler: (() => void) | undefined,
  inModal = false,
): void {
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
    return handlers.register(action, () => latest.current?.(), inModal);
  }, [handlers, action, bound, inModal]);
}
