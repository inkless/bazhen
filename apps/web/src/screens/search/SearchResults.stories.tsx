import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { NOW } from "../../subjects/notebook.fixture.ts";
import {
  answerOf,
  foundTask,
  lineIn,
  MAILBOX,
  MERMAID,
  namedFile,
  PLANS,
  RELOAD,
} from "../../subjects/search.fixture.ts";
import type { Fewer, HeldSearch, Search, Searching, Sought } from "../../subjects/search.ts";
import { ListPage } from "../list/ListPage.tsx";
import { SearchResults } from "./SearchResults.tsx";

export default { title: "Search results", component: SearchResults } satisfies StoryMeta;

const nothing = () => undefined;

type ShownProps = Partial<Searching> & {
  found?: Search;
  sought?: Sought;
  fewer?: readonly Fewer[];
  opened?: Partial<Pick<HeldSearch, "isAllNames" | "called">>;
};

function Shown({
  found = answerOf(RELOAD),
  sought = { find: "reload button", project: "larkspur" },
  fewer,
  opened,
  ...searching
}: ShownProps) {
  return (
    <div style={{ display: "flex", flexDirection: "column", height: "90vh" }}>
      <ListPage title="Notebook" sections="What was found">
        <SearchResults
          searching={{
            held: {
              sought,
              found,
              at: NOW,
              turn: 0,
              isReadOn: false,
              isAllNames: false,
              called: new Map(),
              ...opened,
            },
            isSearching: false,
            failure: null,
            again: nothing,
            readMore: undefined,
            moreNames: nothing,
            moreCalled: nothing,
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

const FOR_MAILBOX: Sought = { find: "mailbox", project: "larkspur" };

const LINES = [
  foundTask(
    163,
    "Mailbox keeps a closed agent's timers",
    "heading",
    lineIn(163, "plan.md", "Mailbox: what it holds, and for how long"),
  ),
  foundTask(
    214,
    "Keep both when the same paragraph changed on two devices",
    "text",
    lineIn(214, "merge.html", "Each device has a mailbox of its own.", "How two versions meet"),
  ),
];

/** What is called so over what says so; the first three names, and what opens the others. */
export const NamesFirst = () => (
  <Shown sought={FOR_MAILBOX} found={answerOf(LINES, { names: [...MAILBOX] })} />
);

/** Every name, and nothing that says so. */
export const AllNames = () => (
  <Shown
    sought={FOR_MAILBOX}
    found={answerOf([], { names: [...MAILBOX] })}
    opened={{ isAllNames: true }}
  />
);

const FOR_PLAN: Sought = { find: "plan", project: "larkspur" };
const SO_CALLED = answerOf([], { names: [...PLANS], nameCount: 1_318, namesNext: "more" });

/** A common name: one row stands for all that are called so. */
export const ManyOfOneName = () => <Shown sought={FOR_PLAN} found={SO_CALLED} />;

/** Those called so, opened under the row that stood for them. */
export const ManyOfOneNameOpened = () => (
  <Shown
    sought={FOR_PLAN}
    found={SO_CALLED}
    opened={{
      called: new Map([
        [
          "plan.md",
          {
            names: [
              namedFile("plan.md", [12, "Keep a draft"]),
              namedFile("plan.md", [13, "Sort the list"], { below: "old" }),
            ],
            next: "more",
          },
        ],
      ]),
    }}
  />
);

/** Nothing has the word as it was typed, and some names are like it. */
export const NamesLikeIt = () => (
  <Shown
    sought={{ find: "mermiad", project: "larkspur" }}
    found={answerOf([], { names: [...MERMAID] })}
  />
);

/** Each place in a text the words can be, the best first. */
export const EveryPart = () => (
  <Shown found={answerOf(RELOAD, { elsewhere: [{ project: "quince", count: 2 }] })} />
);

/** In every project, each result after its project's name, with more to read. */
export const EveryProject = () => (
  <Shown
    sought={{ find: "reload button" }}
    found={answerOf(RELOAD.slice(0, 4), { names: MAILBOX.slice(1, 3), next: "more" })}
    readMore={nothing}
  />
);

const SIZES = [1180, 1074, 1065, 1151, 905, 12].map((n) =>
  foundTask(n, `The size of terminal ${n}`, "text", lineIn(n, "plan.md", "Its size is kept.")),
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
    found={answerOf([foundTask(7, LONG, "text", lineIn(7, `${LONG}.md`, `longer ${LONG}`, LONG))], {
      names: [namedFile(`${LONG}.md`, [7, LONG], { below: LONG, alike: 12 })],
    })}
  />
);
