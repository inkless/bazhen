import {
  createContext,
  type Dispatch,
  type ReactNode,
  type RefObject,
  type SetStateAction,
  use,
  useCallback,
  useMemo,
  useRef,
  useState,
} from "react";
import type { ReadLists } from "../../subjects/paged.ts";
import type { FileKind, HeldSearch } from "../../subjects/search.ts";
import type { Written } from "../../subjects/written.ts";
import type { When } from "../list/when.ts";
import type { Picked } from "./folders.ts";

/** What the page is narrowed to by its head, beside a project. */
export interface Narrowed {
  readonly kind: FileKind | "any";
  readonly when: When;
}

/** What the person chose on the notebook's first page, or asked of a folder. */
export interface NotebookChoices extends Narrowed {
  /** The project picked in its menu; null until one is. */
  readonly picked: Picked | null;
  readonly pick: (picked: Picked) => void;
  /** Every project that something written was seen in, null for none, whatever it is narrowed to now. */
  readonly seen: readonly (string | null)[];
  readonly see: (projects: readonly (string | null)[]) => void;
  readonly narrow: (to: Partial<Narrowed>) => void;
  /** Whether every day is drawn, not what was written last. */
  readonly isAll: boolean;
  readonly showAll: (isAll: boolean) => void;
  /** What was read of what is written. */
  readonly kept: RefObject<ReadLists<"written", Written> | null>;
  /** How far it was scrolled when it last showed what `of` says; its top if that wasn't last. */
  readonly topOf: (of: string) => number;
  readonly scrolled: (of: string, top: number) => void;
  /** What is typed in its box. */
  readonly query: string;
  readonly find: (query: string) => void;
  /** What was found last for what is typed there. */
  readonly searched: HeldSearch | null;
  readonly keepSearched: Dispatch<SetStateAction<HeldSearch | null>>;
  /** The file, by its place, that a folder is to open at with all its files listed; null once it did. */
  readonly listing: string | null;
  readonly list: (place: string | null) => void;
}

const ChoicesContext = createContext<NotebookChoices | null>(null);

const FIRST = { picked: null, kind: "any", when: "any", isAll: false } as const;

type Chosen = Narrowed & { readonly picked: Picked | null; readonly isAll: boolean };

function useOwnChoices(): NotebookChoices {
  const [chosen, choose] = useState<Chosen>(FIRST);
  const kept = useRef<ReadLists<"written", Written> | null>(null);
  const place = useRef({ of: "", top: 0 });
  const [seen, setSeen] = useState<readonly (string | null)[]>([]);
  const see = useCallback((projects: readonly (string | null)[]) => {
    setSeen((last) => {
      const all = [...new Set([...last, ...projects])];
      return all.length === last.length ? last : all;
    });
  }, []);
  const [query, setQuery] = useState("");
  const [searched, keepSearched] = useState<HeldSearch | null>(null);
  const find = useCallback((typed: string) => {
    setQuery(typed);
    if (typed.trim() === "") keepSearched(null);
  }, []);
  const [listing, list] = useState<string | null>(null);
  return useMemo(
    () => ({
      ...chosen,
      seen,
      see,
      query,
      find,
      searched,
      keepSearched,
      listing,
      list,
      kept,
      topOf: (of) => (place.current.of === of ? place.current.top : 0),
      scrolled: (of, top) => {
        place.current = { of, top };
      },
      pick: (picked) => choose((last) => ({ ...last, picked, isAll: false })),
      narrow: (to) => choose((last) => ({ ...last, ...to, isAll: false })),
      showAll: (isAll) => choose((last) => ({ ...last, isAll })),
    }),
    [chosen, seen, see, query, find, searched, listing],
  );
}

/** Keeps the page's choices for the app's life, as opening a file takes the page away. */
export function NotebookChoicesProvider({ children }: { children: ReactNode }) {
  return <ChoicesContext value={useOwnChoices()}>{children}</ChoicesContext>;
}

/** The page's choices: those kept above it, or its own where nothing keeps them. */
export function useNotebookChoices(): NotebookChoices {
  const own = useOwnChoices();
  return use(ChoicesContext) ?? own;
}
