/** What stands around a page of the Notebook: the fleet's rail, and the files beside it. */
export interface Around {
  readonly rail: boolean;
  readonly files: boolean;
}

/** How a page of the Notebook is laid out in this window, until it is reloaded. */
export interface PageLayout {
  /** Whether the files stand beside it, but for while the person focuses on it. */
  readonly files: boolean;
  /** Whether the answers to its decisions do, at any time. */
  readonly answers: boolean;
  /** What stands around it while the person focuses on it; null while they don't. */
  readonly focus: Around | null;
}

export interface PageLayoutStore {
  readonly current: () => PageLayout;
  /** Shows or hides the files, for as long as the focus lasts if there is one. */
  readonly showFiles: (isShown: boolean) => void;
  readonly showAnswers: (isShown: boolean) => void;
  /** Shows or hides the rail for as long as the focus lasts; nothing without one. */
  readonly showRail: (isShown: boolean) => void;
  /** Puts away all that stands around the page, or brings back exactly what did. */
  readonly toggleFocus: () => void;
  /** Calls `wake` on each change, until the returned stop. */
  readonly watch: (wake: () => void) => () => void;
}

const NOTHING: Around = { rail: false, files: false };

export function createPageLayout(): PageLayoutStore {
  let state: PageLayout = { files: true, answers: true, focus: null };
  const wakes = new Set<() => void>();
  const change = (over: Partial<PageLayout>) => {
    state = { ...state, ...over };
    for (const wake of wakes) wake();
  };
  return {
    current: () => state,
    showFiles: (files) =>
      change(state.focus === null ? { files } : { focus: { ...state.focus, files } }),
    showAnswers: (answers) => change({ answers }),
    showRail: (rail) => {
      if (state.focus !== null) change({ focus: { ...state.focus, rail } });
    },
    toggleFocus: () => change({ focus: state.focus === null ? NOTHING : null }),
    watch(wake) {
      wakes.add(wake);
      return () => {
        wakes.delete(wake);
      };
    },
  };
}
