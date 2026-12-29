import {
  countOf,
  type SearchBox,
  type Sought,
  useFewer,
  useSearch,
  useWider,
} from "../../subjects/search.ts";
import { SearchResults, type SearchResultsProps } from "./SearchResults.tsx";

export type FoundProps = Pick<SearchResultsProps, "now"> & {
  sought: Sought;
  box: Pick<SearchBox, "find" | "searched" | "keepSearched">;
  /** Seeks the same in every project. */
  onEverywhere: () => void;
  /** Seeks the same with nothing chosen in the page's menus but the project. */
  onAny: () => void;
};

/** What is found for `sought`, live, in place of what the page lists. */
export function Found({ sought, box, now, onEverywhere, onAny }: FoundProps) {
  const searching = useSearch(sought, [box.searched, box.keepSearched]);
  const { held } = searching;
  const isNone = held !== null && !held.found.outOfTime && countOf(held.found) === 0;
  const none = isNone ? held.sought : null;
  const isEmpty = isNone && held.found.names.length === 0;
  return (
    <SearchResults
      searching={searching}
      fewer={useFewer(isEmpty ? held.sought : null)}
      wider={useWider(none)}
      now={now}
      onSeek={({ find, isEverywhere = false, isOfAny = false }) => {
        if (find !== undefined) box.find(find);
        if (isEverywhere) onEverywhere();
        if (isOfAny) onAny();
      }}
    />
  );
}
