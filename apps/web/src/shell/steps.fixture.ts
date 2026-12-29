import { vi } from "vitest";

/**
 * Gives the page a history of `of` pages of the app's, at the one `at`, as `window.navigation` tells
 * of it. `come` is how each step ends; the page is there at once.
 */
export function historyOf(at: number, of: number, come = () => Promise.resolve()) {
  const went: number[] = [];
  let now = at;
  const entries = Array.from({ length: of }, (_, index) => ({ index, key: String(index) }));
  const navigation = {
    entries: () => entries,
    traverseTo(key: string) {
      went.push(Number(key));
      const end = come();
      const arrive = () => {
        now = Number(key);
      };
      return { committed: end.then(arrive), finished: end };
    },
    get currentEntry() {
      return entries[now];
    },
  };
  vi.stubGlobal("navigation", navigation);
  return { went };
}
