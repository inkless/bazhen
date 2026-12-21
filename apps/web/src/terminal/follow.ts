/** Where a view is in its terminal's output. */
export interface Follow {
  /** At the bottom, so new output scrolls into view. */
  readonly following: boolean;
  /** The lines that came in since the view was scrolled back. */
  readonly behind: number;
}

export const FOLLOWING: Follow = { following: true, behind: 0 };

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

  const look = (): Follow => {
    const buffer = term.buffer.active;
    // The alternate screen has no scrollback; the normal one keeps its place under it.
    if (buffer.type === "alternate") return FOLLOWING;
    if (buffer.viewportY >= buffer.baseY) {
      left?.dispose();
      left = undefined;
      return FOLLOWING;
    }
    left ??= term.registerMarker(-buffer.cursorY);
    // Trimmed away, so all that is left of the history came in since.
    const from = left === undefined || left.isDisposed ? 0 : left.line;
    return { following: false, behind: Math.max(0, buffer.baseY - from) };
  };
  const tell = (now: Follow) => {
    if (now.following === last.following && now.behind === last.behind) return;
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
    term.onResize(() => tell(look())),
  ];
  return () => {
    for (const watch of watches) watch.dispose();
    left?.dispose();
  };
}
