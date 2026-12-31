import {
  createContext,
  useContext,
  useEffect,
  useId,
  useRef,
  useState,
  type ComponentType,
  type ReactNode,
} from "react";
import { OverlayRoot } from "./OverlayRoot.tsx";
import { themeStore } from "./theme.ts";
import type { Scheme } from "./token-sheet.ts";
import "./story-kit.css";

/**
 * A story file's default export, in the Component Story Format's shape. `component` is the
 * component the file covers; it is left out only by a story of no component, such as the colour
 * tokens.
 */
export interface StoryMeta {
  readonly title: string;
  readonly component?: ComponentType<never>;
  /**
   * Its stories draw an overlay already open, such as a dialog or a menu. The gallery's index,
   * which shows a file's stories together, draws each of these only once asked to: several open at
   * once would fight over focus and cover the index.
   */
  readonly overlay?: true;
}

/** The scheme a story is drawn in: its page's. */
export const SchemeContext = createContext<Scheme>("light");

export const useScheme = () => useContext(SchemeContext);

/** A store that keeps its choice to itself, so the story never changes this device's theme. */
export function ownThemeStore() {
  const items = new Map<string, string>();
  return themeStore({
    storage: {
      read: (key) => items.get(key) ?? null,
      write: (key, value) => {
        if (value === null) items.delete(key);
        else items.set(key, value);
      },
    },
    root: { dataset: {} },
    matchMedia: () => ({ matches: false, addEventListener: () => {} }),
    events: { addEventListener: () => {} },
  });
}

/** One labelled row of a story: what it shows, then the component in that state. */
export function Case({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="story-case">
      <span>{label}</span>
      {children}
    </div>
  );
}

/**
 * Its children, with every overlay they open mounted in the story rather than in the page's body,
 * so on the index each story holds its own: a toast region is fixed to the window, and a story's
 * box there contains what is fixed in it. The element they mount in has no box of its own, so it moves
 * nothing, and where nothing contains it, as on a story's page alone, an overlay is drawn as it
 * would be in the body.
 */
export function Overlaid({ children }: { children: ReactNode }) {
  const overlays = useId();
  const [element, setElement] = useState<HTMLElement | null>(null);
  // An overlay open from the first render looks for its element then, before this one is in the
  // page, and would mount in the body: the children wait for it, before anything is painted.
  return (
    <>
      <div id={overlays} className="story-overlays" ref={setElement} />
      <OverlayRoot container={overlays}>{element === null ? null : children}</OverlayRoot>
    </>
  );
}

const after = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

/**
 * How often, and how many times, `Pressed` looks for a thing before it fails the story: what it
 * waits on may draw late. Counted in looks, not by the clock, which the gallery's tests fix.
 */
const LOOK_EVERY_MS = 50;
const LOOKS = 100;

/** By its words alone, without the key that a `Button` may show after them. */
const buttonNamed = (box: HTMLElement, name: string) =>
  [...box.querySelectorAll("button")].find((b) => {
    const words = b.querySelector(".button-label") ?? b;
    return (b.getAttribute("aria-label") ?? words.textContent?.trim()) === name;
  });

/**
 * Its children, with each button `names` names pressed in turn once they have drawn, as a person
 * would: what a story can't reach otherwise, such as an action in flight or refused. Each button
 * is looked for until it shows, as one that a view's answer draws shows late, and a name not found
 * within `LOOKS` looks fails the story. It is `aria-busy` until a turn of the event loop after
 * the last press, and draws nothing until then, so the gallery doesn't shoot a state half-way and
 * no frame of one is ever painted. An answer that draws in a render of its own can come later:
 * wait for what it shows with `ShownOnce`. A press leaves no focus behind, as a mouse's shows no
 * ring.
 *
 * `until` is a selector it also waits for after the last press, such as a dialog's field once it
 * has focus, which React Aria gives it a frame after the dialog draws. What a press opens is hidden
 * with the rest only if it mounts in here, so `Overlaid` goes inside.
 */
export function Pressed({
  names,
  until,
  children,
}: {
  names: readonly string[];
  until?: string;
  children: ReactNode;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [presses] = useState(names);
  const [done, setDone] = useState(false);
  const [failure, setFailure] = useState<Error | null>(null);
  useEffect(() => {
    let stopped = false;
    /** What `find` finds in the box, looked for until it shows; undefined once unmounted. */
    const lookFor = async <T extends Element>(
      find: (box: HTMLElement) => T | null | undefined,
      missing: string,
    ): Promise<T | undefined> => {
      for (let look = 0; look < LOOKS; look++) {
        await after(look === 0 ? 0 : LOOK_EVERY_MS);
        if (stopped || box.current === null) return undefined;
        const found = find(box.current);
        if (found) return found;
      }
      throw new Error(`Pressed: ${missing}`);
    };
    const press = async () => {
      for (const name of presses) {
        const button = await lookFor((el) => buttonNamed(el, name), `no button "${name}" to press`);
        if (button === undefined) return;
        button.click();
        button.blur();
      }
      if (until !== undefined) {
        await lookFor((el) => el.querySelector(until), `nothing matches "${until}"`);
      }
      await after(0);
      if (!stopped) setDone(true);
    };
    press().catch((error: unknown) => {
      if (!stopped) setFailure(error instanceof Error ? error : new Error(String(error)));
    });
    return () => {
      stopped = true;
    };
  }, [presses, until]);
  if (failure !== null) throw failure;
  return (
    <div ref={box} className="story-wait" aria-busy={!done}>
      {children}
    </div>
  );
}

/**
 * Its children, `aria-busy` and drawn as nothing until something `selector` matches is among
 * them: for what draws only after a delay, such as a skeleton or an answer, so the gallery doesn't
 * shoot what comes before it.
 */
export function ShownOnce({ selector, children }: { selector: string; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const [shown, setShown] = useState(false);
  useEffect(() => {
    const element = box.current;
    if (element === null) return undefined;
    const look = () => {
      if (element.querySelector(selector) !== null) setShown(true);
    };
    const watch = new MutationObserver(look);
    watch.observe(element, { childList: true, subtree: true, attributes: true });
    look();
    return () => watch.disconnect();
  }, [selector]);
  return (
    <div ref={box} className="story-wait" aria-busy={!shown}>
      {children}
    </div>
  );
}
