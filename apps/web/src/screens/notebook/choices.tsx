import {
  createContext,
  type Dispatch,
  type ReactNode,
  type SetStateAction,
  use,
  useCallback,
  useMemo,
  useState,
} from "react";
import type { HeldSearch } from "../../subjects/search.ts";
import type { Picked } from "./folders.ts";

/** What the person chose on the notebook's first page, or asked of a folder. */
export interface NotebookChoices {
  /** The project picked in its menu; null until one is. */
  readonly picked: Picked | null;
  readonly pick: (picked: Picked) => void;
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

function useOwnChoices(): NotebookChoices {
  const [picked, pick] = useState<Picked | null>(null);
  const [query, setQuery] = useState("");
  const [searched, keepSearched] = useState<HeldSearch | null>(null);
  const find = useCallback((typed: string) => {
    setQuery(typed);
    if (typed.trim() === "") keepSearched(null);
  }, []);
  const [listing, list] = useState<string | null>(null);
  return useMemo(
    () => ({ picked, pick, query, find, searched, keepSearched, listing, list }),
    [picked, query, find, searched, listing],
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
