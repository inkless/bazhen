import { createContext, type ReactNode, use, useMemo, useState } from "react";

/** What the person chose on the board. */
export interface BoardChoices {
  /** The segment picked in its switch; null until one is. */
  readonly picked: string | null;
  readonly pick: (segment: string) => void;
  /** Whether the backlog is drawn. */
  readonly isUnfolded: boolean;
  readonly unfold: (isUnfolded: boolean) => void;
}

const ChoicesContext = createContext<BoardChoices | null>(null);

function useOwnChoices(): BoardChoices {
  const [picked, pick] = useState<string | null>(null);
  const [isUnfolded, unfold] = useState(false);
  return useMemo(() => ({ picked, pick, isUnfolded, unfold }), [picked, isUnfolded]);
}

/** Keeps the board's choices for the page's life, as opening a task takes the board away. */
export function BoardChoicesProvider({ children }: { children: ReactNode }) {
  return <ChoicesContext value={useOwnChoices()}>{children}</ChoicesContext>;
}

/** The board's choices: those kept above it, or its own where nothing keeps them. */
export function useBoardChoices(): BoardChoices {
  const own = useOwnChoices();
  return use(ChoicesContext) ?? own;
}
