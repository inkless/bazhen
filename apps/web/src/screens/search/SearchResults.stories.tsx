import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { NOW } from "../../subjects/notebook.fixture.ts";
import { answerOf, foundTask, lineIn, RELOAD } from "../../subjects/search.fixture.ts";
import type { Fewer, Search, Searching, Sought } from "../../subjects/search.ts";
import { ListPage } from "../list/ListPage.tsx";
import { SearchResults } from "./SearchResults.tsx";

export default { title: "Search results", component: SearchResults } satisfies StoryMeta;

const nothing = () => undefined;

type ShownProps = Partial<Searching> & {
  found?: Search;
  sought?: Sought;
  fewer?: readonly Fewer[];
};

function Shown({
  found = answerOf(RELOAD),
  sought = { find: "reload button", project: "larkspur" },
  fewer,
  ...searching
}: ShownProps) {
  return (
    <div style={{ display: "flex", flexDirection: "column", height: "90vh" }}>
      <ListPage title="Notebook" sections="What was found">
        <SearchResults
          searching={{
            held: { sought, found, at: NOW, turn: 0, unfolded: [], isReadOn: false },
            isSearching: false,
            failure: null,
            again: nothing,
            readMore: undefined,
            unfold: nothing,
            ...searching,
          }}
          fewer={fewer ?? null}
          now={NOW}
          onSeek={nothing}
        />
      </ListPage>
    </div>
  );
}

/** Each place the words can be, the best first; what has them apart, or in a file's name alone, is folded. */
export const EveryPart = () => (
  <Shown found={answerOf(RELOAD, { elsewhere: [{ project: "quince", count: 2 }] })} />
);

/** In every project, each result after its project's name, with more to read. */
export const EveryProject = () => (
  <Shown
    sought={{ find: "reload button" }}
    found={answerOf(RELOAD.slice(0, 4), { next: "more" })}
    readMore={nothing}
  />
);

const SIZES = [1180, 1074, 1065, 1151, 905, 12].map((n) =>
  foundTask(n, `The size of terminal ${n}`, "name", lineIn(n, "plan.md", "Its size is kept.")),
);

/** Nothing has every word, so what has all but one is shown. */
export const NothingFound = () => (
  <Shown
    sought={{ find: "wiindow size", project: "larkspur" }}
    found={answerOf([])}
    fewer={[
      {
        word: "wiindow",
        sought: { find: "size", project: "larkspur" },
        found: answerOf(SIZES),
      },
    ]}
  />
);

/** The search ran out of time before it found anything, which isn't that there is nothing. */
export const OutOfTime = () => (
  <Shown found={answerOf([], { outOfTime: true, more: true, leftOut: 37_706 })} />
);

/** The search ran out of time, with some found. */
export const CutShort = () => (
  <Shown found={answerOf(RELOAD.slice(0, 3), { outOfTime: true, leftOut: 9_351 })} />
);

/** Files too large, or closed to the daemon. */
export const LeftOut = () => (
  <Shown found={answerOf(RELOAD.slice(0, 1), { leftOut: 3, more: true })} />
);

/** What was found stands where the next search failed. */
export const Failed = () => <Shown failure="the daemon doesn't answer" />;

/** Before the first answer. */
export const Loading = () => <Shown held={null} isSearching />;

const LONG = "a-name-with-no-space-in-it-that-is-longer-than-a-phone-is-wide-".repeat(2);

/** Names and lines too long for a narrow room. */
export const LongNames = () => (
  <Shown
    sought={{ find: "longer" }}
    found={answerOf([foundTask(7, LONG, "text", lineIn(7, `${LONG}.md`, `longer ${LONG}`, LONG))])}
  />
);
