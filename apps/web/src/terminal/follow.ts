/** Where a view is in its terminal's output. */
export interface Follow {
  /** At the bottom, so new output scrolls into view. */
  readonly following: boolean;
  /** The lines that came in since the view was scrolled back. */
  readonly behind: number;
  /** The program is on its alternate screen, whose place in the output only the program knows. */
  readonly alternate: boolean;
}

export const FOLLOWING: Follow = { following: true, behind: 0, alternate: false };

interface Disposable {
  dispose(): void;
}

interface Marker extends Disposable {
  readonly isDisposed: boolean;
  readonly line: number;
}

/** What is used here of xterm.js's terminal, which its headless one has too. */
interface Followed {
  readonly buffer: {
    readonly active: {
      readonly type: "normal" | "alternate";
      readonly viewportY: number;
      readonly baseY: number;
      readonly cursorY: number;
    };
    readonly normal: { readonly baseY: number };
  };
  registerMarker(cursorYOffset: number): Marker | undefined;
  onScroll(run: () => void): Disposable;
  onWriteParsed(run: () => void): Disposable;
  onResize(run: () => void): Disposable;
}

/** Tells `changed` when the view leaves the bottom or comes back, and what came in meanwhile. */
export function watchFollow(term: Followed, changed: (now: Follow) => void): () => void {
  let last = FOLLOWING;
  /** On the first line of the live screen as the view left it: xterm.js moves it as lines trim. */
  let left: Marker | undefined;
  /** The lines resizes have moved into the scrollback since, less those moved out. */
  let moved = 0;
  let behind = 0;

  const count = () => {
    // Trimmed away, so all that is left of the history came in since.
    if (left === undefined || left.isDisposed) return term.buffer.normal.baseY;
    return Math.max(0, term.buffer.normal.baseY - left.line - moved);
  };
  const look = (): Follow => {
    const buffer = term.buffer.active;
    // The alternate screen has no scrollback; the normal one keeps its place under it.
    if (buffer.type === "alternate") return { ...FOLLOWING, alternate: true };
    if (buffer.viewportY >= buffer.baseY) {
      left?.dispose();
      left = undefined;
      moved = 0;
      behind = 0;
      return FOLLOWING;
    }
    left ??= term.registerMarker(-buffer.cursorY);
    behind = count();
    return { following: false, behind, alternate: false };
  };
  const tell = (now: Follow) => {
    if (
      now.following === last.following &&
      now.behind === last.behind &&
      now.alternate === last.alternate
    ) {
      return;
    }
    last = now;
    changed(now);
  };

  const watches = [
    // It also fires for each line of output, whose count waits for the write to be parsed.
    term.onScroll(() => {
      const now = look();
      if (now.following !== last.following) tell(now);
    }),
    term.onWriteParsed(() => tell(look())),
    term.onResize(() => {
      // The normal screen's lines move even while a program is on the alternate one.
      if (left?.isDisposed === false) moved = term.buffer.normal.baseY - left.line - behind;
      tell(look());
    }),
  ];
  return () => {
    for (const watch of watches) watch.dispose();
    left?.dispose();
  };
}
