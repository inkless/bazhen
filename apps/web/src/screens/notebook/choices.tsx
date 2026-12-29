import {
  createContext,
  type ReactNode,
  type RefObject,
  use,
  useCallback,
  useMemo,
  useRef,
  useState,
} from "react";
import { SeekContext } from "../../shell/go-to/seek.ts";
import type { Parts } from "../../subjects/notebook-level.ts";
import type { ReadLists } from "../../subjects/paged.ts";
import { type FileKind, type SearchBox, useSearchBox } from "../../subjects/search.ts";
import type { Written } from "../../subjects/written.ts";
import type { When } from "../list/when.ts";
import type { Picked } from "./folders.ts";

/** What the page is narrowed to by its head, beside a project. */
export interface Narrowed {
  readonly kind: FileKind | "any";
  readonly when: When;
}

/** What the person chose on the notebook's first page, or asked of a folder. */
export interface NotebookChoices extends Narrowed, SearchBox {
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
  /** How far it was scrolled when it last showed what `of` says; its top if it never did. */
  readonly topOf: (of: string) => number;
  readonly scrolled: (of: string, top: number) => void;
  /** How many parts of each folder are shown. */
  readonly parts: Parts;
  /** Keeps how far the file at `place` is scrolled as the person follows a link in it. */
  readonly leaveAt: (place: string, top: number) => void;
  /** How far the file at `place` was scrolled then, told once, for when they come back; null if they didn't. */
  readonly backAt: (place: string) => number | null;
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
  const [places] = useState(() => new Map<string, number>());
  const [parts] = useState((): Parts => new Map());
  const [tops] = useState(() => new Map<string, number>());
  const leaveAt = useCallback((at: string, top: number) => void tops.set(at, top), [tops]);
  const backAt = useCallback(
    (at: string) => {
      const top = tops.get(at) ?? null;
      tops.delete(at);
      return top;
    },
    [tops],
  );
  const [seen, setSeen] = useState<readonly (string | null)[]>([]);
  const see = useCallback((projects: readonly (string | null)[]) => {
    setSeen((last) => {
      const all = [...new Set([...last, ...projects])];
      return all.length === last.length ? last : all;
    });
  }, []);
  const box = useSearchBox();
  const [listing, list] = useState<string | null>(null);
  return useMemo(
    () => ({
      ...chosen,
      seen,
      see,
      ...box,
      listing,
      list,
      kept,
      leaveAt,
      backAt,
      parts,
      topOf: (of) => places.get(of) ?? 0,
      scrolled: (of, top) => void places.set(of, top),
      pick: (picked) => choose((last) => ({ ...last, picked, isAll: false })),
      narrow: (to) => choose((last) => ({ ...last, ...to, isAll: false })),
      showAll: (isAll) => choose((last) => ({ ...last, isAll })),
    }),
    [chosen, seen, see, box, listing, leaveAt, backAt, parts, places],
  );
}

/** Keeps the page's choices for the app's life, as opening a file takes the page away. */
export function NotebookChoicesProvider({ children }: { children: ReactNode }) {
  const choices = useOwnChoices();
  const { pick, narrow, find } = choices;
  const seek = useCallback(
    (words: string) => {
      pick("all");
      narrow({ kind: "any", when: "any" });
      find(words);
    },
    [pick, narrow, find],
  );
  return (
    <ChoicesContext value={choices}>
      <SeekContext value={seek}>{children}</SeekContext>
    </ChoicesContext>
  );
}

/** The page's choices: those kept above it, or its own where nothing keeps them. */
export function useNotebookChoices(): NotebookChoices {
  const own = useOwnChoices();
  return use(ChoicesContext) ?? own;
}
