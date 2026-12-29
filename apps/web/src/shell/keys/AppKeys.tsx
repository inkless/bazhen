import {
  createContext,
  type ReactNode,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { isApple } from "@bazhen/web-ui/keys.ts";
import { isDesktop } from "../../host/host.ts";
import type { ServedKeys } from "../../subjects/keys.ts";
import { type KeyMap, keyMapFrom } from "../../terminal/keymap.ts";
import { DeviceKeysContext, KeyMapContext } from "../../terminal/streams.ts";
import { type AppBindings, bindingsFrom, NOTHING_SERVED } from "./bindings.ts";
import { answerAsked, pressesOf } from "./frame-keys.ts";
import { type AppKeyHandlers, appKeyHandlers, behindModal, listenForAppKeys } from "./listen.ts";
import { answerMenu } from "./menu.ts";
import type { AppAction } from "./table.ts";

const Handlers = createContext<AppKeyHandlers | null>(null);
const Served = createContext<ServedKeys>(NOTHING_SERVED);

/**
 * The app's keys, for everything inside it: the defaults under what config.toml `served`, for its
 * terminals too, one listener, and the handlers its parts register, in `handlers` if given, as a
 * story gives them registered up front.
 */
export function AppKeysProvider({
  children,
  served = NOTHING_SERVED,
  handlers: given,
}: {
  children?: ReactNode;
  served?: ServedKeys;
  handlers?: AppKeyHandlers;
}) {
  const [handlers] = useState(() => given ?? appKeyHandlers((problem) => console.error(problem)));
  const { keys } = useMemo(
    () => bindingsFrom(served, isApple(navigator.userAgent), isDesktop(navigator.userAgent)),
    [served],
  );
  const latest = useRef(keys);
  useLayoutEffect(() => {
    latest.current = keys;
  }, [keys]);
  useEffect(
    () =>
      listenForAppKeys(
        {
          window,
          activeElement: () => document.activeElement,
          modalOpen: () => behindModal(document.getElementById("root")),
        },
        handlers,
        () => latest.current,
        isApple(navigator.userAgent),
      ),
    [handlers],
  );
  useEffect(() => {
    const { userAgent } = navigator;
    if (!isDesktop(userAgent)) return undefined;
    return answerAsked(window, () => pressesOf(handlers, latest.current, isApple(userAgent)));
  }, [handlers]);
  useEffect(
    () => (isDesktop(navigator.userAgent) ? answerMenu(window, handlers) : undefined),
    [handlers],
  );
  return (
    <Handlers value={handlers}>
      <Served value={served}>
        <TerminalKeys>{children}</TerminalKeys>
      </Served>
    </Handlers>
  );
}

/**
 * The keys as they are now, for Apple's keyboards or the others, in the desktop window or a tab,
 * where the page is by default. What shows a key reads it here. Outside an `AppKeysProvider`, as in
 * a story, they are the defaults.
 */
export function useAppBindings(
  apple = isApple(navigator.userAgent),
  desktop = isDesktop(navigator.userAgent),
): AppBindings {
  const served = useContext(Served);
  return useMemo(() => bindingsFrom(served, apple, desktop), [served, apple, desktop]);
}

/** What a terminal's keys send now, for Apple's keyboards or the others. */
export function useTerminalKeyMap(apple: boolean): KeyMap {
  const { terminal } = useContext(Served);
  const own = useContext(DeviceKeysContext);
  return useMemo(() => keyMapFrom(apple, terminal, own), [apple, terminal, own]);
}

function TerminalKeys({ children }: { children: ReactNode }) {
  return (
    <KeyMapContext value={useTerminalKeyMap(isApple(navigator.userAgent))}>
      {children}
    </KeyMapContext>
  );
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
