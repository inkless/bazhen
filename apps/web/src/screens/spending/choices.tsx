import { createContext, type ReactNode, use, useMemo, useState } from "react";
import { EVERY } from "../../shell/project.tsx";
import type { SpendingDays } from "../../subjects/spending.ts";

interface Chosen {
  readonly days: SpendingDays;
  /** The id of the project whose agents alone count; `EVERY`'s for all. */
  readonly project: string;
  /** Whether more agents are listed than the first few. */
  readonly isAll: boolean;
}

/** What the person chose on the page of what agents spend. */
export interface SpendingChoices extends Chosen {
  readonly choose: (to: Partial<Chosen>) => void;
}

const FIRST: Chosen = { days: 7, project: EVERY.id, isAll: false };

const ChoicesContext = createContext<SpendingChoices | null>(null);

function useOwnChoices(): SpendingChoices {
  const [chosen, setChosen] = useState(FIRST);
  return useMemo(
    () => ({ ...chosen, choose: (to) => setChosen((last) => ({ ...last, ...to })) }),
    [chosen],
  );
}

/** Keeps the choices for the page's life, as opening an agent takes the page away. */
export function SpendingChoicesProvider({ children }: { children: ReactNode }) {
  return <ChoicesContext value={useOwnChoices()}>{children}</ChoicesContext>;
}

/** The choices kept above, or the caller's own where nothing keeps them. */
export function useSpendingChoices(): SpendingChoices {
  const own = useOwnChoices();
  return use(ChoicesContext) ?? own;
}
