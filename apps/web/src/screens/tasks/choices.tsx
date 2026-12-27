import {
  createContext,
  type ReactNode,
  type RefObject,
  use,
  useMemo,
  useRef,
  useState,
} from "react";
import type { ReadLists } from "../../subjects/paged.ts";
import type { ListedTask, StateList } from "../../subjects/task-list.ts";
import { type SearchBox, useSearchBox } from "../../subjects/search.ts";
import type { When } from "../list/when.ts";

/** What the board is narrowed to by its head. */
export interface Narrowed {
  readonly state: StateList | "any";
  readonly when: When;
}

/** A list of the board: a state's tasks, or every task there is. */
export type BoardList = StateList | "every";

/** What the person chose on the board, and where they left it. */
export interface BoardChoices extends Narrowed, SearchBox {
  /** The id picked in its switch; null until one is. */
  readonly picked: string | null;
  readonly pick: (id: string) => void;
  readonly narrow: (to: Partial<Narrowed>) => void;
  /** Whether every task is drawn, not what goes on now. */
  readonly isAll: boolean;
  readonly showAll: (isAll: boolean) => void;
  /** What was read of its lists. */
  readonly kept: RefObject<ReadLists<BoardList, ListedTask> | null>;
  /** How far it was scrolled when it was last narrowed as `of` says; its top if it wasn't last. */
  readonly topOf: (of: string) => number;
  readonly scrolled: (of: string, top: number) => void;
}

const ChoicesContext = createContext<BoardChoices | null>(null);

const FIRST = { picked: null, state: "any", when: "any", isAll: false } as const;

type Chosen = Narrowed & { readonly picked: string | null; readonly isAll: boolean };

function useOwnChoices(): BoardChoices {
  const [chosen, choose] = useState<Chosen>(FIRST);
  const kept = useRef<ReadLists<BoardList, ListedTask> | null>(null);
  const place = useRef({ of: "", top: 0 });
  const box = useSearchBox();
  return useMemo(
    () => ({
      ...chosen,
      ...box,
      kept,
      topOf: (of) => (place.current.of === of ? place.current.top : 0),
      scrolled: (of, top) => {
        place.current = { of, top };
      },
      pick: (picked) => choose((last) => ({ ...last, picked, isAll: false })),
      narrow: (to) => choose((last) => ({ ...last, ...to, isAll: false })),
      showAll: (isAll) => choose((last) => ({ ...last, isAll })),
    }),
    [chosen, box],
  );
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
