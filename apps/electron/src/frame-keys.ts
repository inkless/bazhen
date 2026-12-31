import type { Press } from "./zoom.ts";

export interface FramePress extends Press {
  readonly isAutoRepeat: boolean;
}

/**
 * Asks the page which presses it would take now, as `apps/web/src/shell/keys/frame-keys.ts` answers:
 * the modifiers held and where the key sits or what it is called, as `ctrl+shift+BracketLeft`.
 */
export const ASK =
  '(() => { const asked = new CustomEvent("bazhen-presses", { detail: [] }); dispatchEvent(asked); return asked.detail; })()';

export interface FramePage {
  /** Runs `ASK` in the page. */
  readonly ask: () => Promise<unknown>;
  /** Runs `event`, which tells the page of a press. */
  readonly give: (event: string) => void;
}

/**
 * The page's keys while a frame in it has the keyboard, which tells the page of none: a file it shows
 * closed off. Only what main sees pressed comes here, and nothing a frame draws can press a key.
 *
 * Main must say at once whether a press is the page's, so it asks ahead, as Ctrl, Alt or Cmd goes
 * down. Another computer's answer is text from outside: all it can do is have a press in its own
 * frame go to its own page.
 */
export function frameKeys({ ask, give }: FramePage) {
  let taken: ReadonlySet<string> = new Set();
  /** The keys down that the page was given, by where they sit. */
  const down = new Set<string>();
  const look = async () => {
    const said = await ask().catch(() => []);
    taken = new Set(Array.isArray(said) ? said.filter((one) => typeof one === "string") : []);
  };
  return {
    /** Gives the page `press` if it takes it, and answers whether the frame is to go without. */
    takes(press: FramePress): boolean {
      const { type, key, code } = press;
      if (type === "keyUp") {
        // The frame may have it as well, which does nothing there without its press.
        if (down.delete(code)) give(eventOf("keyup", press));
        return false;
      }
      if (type !== "keyDown") return false;
      if (/^(?:Control|Alt|Meta)$/.test(key)) {
        if (!press.isAutoRepeat) void look();
        return false;
      }
      const held = heldOf(press);
      // A key by itself types, so it stays where the person types.
      if (held === "" || held === "shift") return false;
      if (![code, key.toLowerCase()].some((one) => taken.has(`${held}+${one}`))) return false;
      down.add(code);
      give(eventOf("keydown", press));
      return true;
    },
  };
}

const heldOf = ({ control, alt, shift, meta }: Press) =>
  [control && "ctrl", alt && "alt", shift && "shift", meta && "meta"].filter(Boolean).join("+");

const eventOf = (type: string, press: FramePress) => {
  const init = {
    key: press.key,
    code: press.code,
    ctrlKey: press.control,
    altKey: press.alt,
    shiftKey: press.shift,
    metaKey: press.meta,
    repeat: press.isAutoRepeat,
    bubbles: true,
    cancelable: true,
  };
  return `dispatchEvent(new KeyboardEvent("${type}",${JSON.stringify(init)}))`;
};
