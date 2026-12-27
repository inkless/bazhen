import { act } from "react";
import { vi } from "vitest";

/** Stands in for the browser's IntersectionObserver, and answers what tells each end if it is near. */
export function fakeSight() {
  const ends = new Set<(isNear: boolean) => void>();
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      readonly #tell: (isNear: boolean) => void;
      constructor(seen: (entries: { isIntersecting: boolean }[]) => void) {
        this.#tell = (isIntersecting) => seen([{ isIntersecting }]);
      }
      observe() {
        ends.add(this.#tell);
      }
      disconnect() {
        ends.delete(this.#tell);
      }
    },
  );
  /** Scrolls to the end of every list there is, or not that far. */
  const reachEnds = (isNear = true) =>
    act(async () => {
      for (const tell of new Set(ends)) tell(isNear);
    });
  return { ends, reachEnds };
}
