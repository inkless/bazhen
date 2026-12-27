/** How long a copy stays open past the release: as long as browsers let a page copy after a press. */
export const COPY_HELD_MS = 5000;

/**
 * Whether the browser made by `vendor` (`navigator.vendor`) has to be asked for a copy as the
 * mouse goes down, before its text is there. WebKit, so Safari and most browsers on an iPad, lets a
 * page copy for five seconds from the press, whatever the release; before a change during 2026, only
 * while the page handled the press. Others count from the release. This can go once WebKit does.
 */
export const copiesFromPress = (vendor: string): boolean => vendor.startsWith("Apple");

/** A copy the browser was asked for at a press, whose text is still to come. */
export interface PendingCopy {
  /**
   * Gives the copy its text, answering how it went; null, and nothing given, while the mouse is
   * still down, as a program can't have copied that drag yet, and once the copy has ended.
   */
  give(text: string): Promise<void> | null;
  /** Ends the copy, if it has no text yet, leaving the clipboard as it was. */
  drop(): void;
}

/** Asks for a copy by `put` as the mouse goes down. It ends by itself some time past the release. */
export function openCopy(put: (text: Promise<string>) => Promise<void>): PendingCopy {
  const { promise, resolve, reject } = Promise.withResolvers<string>();
  const done = put(promise);
  // One that ends without a text is nobody's to hear of.
  promise.catch(() => {});
  done.catch(() => {});
  const listening = new AbortController();
  let isDue = false;
  let timer: number | undefined;
  const end = () => {
    isDue = false;
    window.clearTimeout(timer);
    listening.abort();
  };
  const drop = () => {
    end();
    // An error, as WebKit puts a reason that is a string in the clipboard.
    reject(new Error("the program copied nothing"));
  };
  const on = { capture: true, signal: listening.signal };
  window.addEventListener(
    "pointerup",
    () => {
      isDue = true;
      timer = window.setTimeout(drop, COPY_HELD_MS);
    },
    { ...on, once: true },
  );
  window.addEventListener("pointercancel", drop, on);
  return {
    give(text) {
      if (!isDue) return null;
      end();
      resolve(text);
      return done;
    },
    drop,
  };
}
