import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useLayoutEffect, useState } from "react";
import { NOW, TEN } from "../../subjects/notebook.fixture.ts";
import { fileRow, levelsOf, shelfOf } from "../../subjects/notebook-level.fixture.ts";
import { OPENED } from "../../subjects/notebook-opened.fixture.ts";
import { useNotebookView } from "../../subjects/notebook-view.ts";
import type { Paged } from "../../subjects/paged.ts";
import { answerOf, foundFile, foundTask, RELOAD } from "../../subjects/search.fixture.ts";
import type { SearchResult } from "../../subjects/search.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { on } from "../../subjects/written.fixture.ts";
import type { Written } from "../../subjects/written.ts";
import { SearchResults } from "../search/SearchResults.tsx";
import { useSizeClass } from "../../shell/size.ts";
import { type NotebookChoices, useNotebookChoices } from "./choices.tsx";
import { FakeApp } from "../app.fixture.tsx";
import { idOf, type Picked } from "./folders.ts";
import { NotebookPage, type NotebookPageProps } from "./NotebookPage.tsx";

export default { title: "Notebook", component: NotebookPage } satisfies StoryMeta;

type File = readonly [path: string, says?: string];

const written = (
  [day, hour, minute]: readonly [number, number, number],
  [n, title]: readonly [number, string],
  files: readonly File[],
  over: Partial<SearchResult> = {},
): Written => ({
  isCut: false,
  result: foundTask(n, title, "text", {
    at: on(day, hour, minute),
    files: files.map(([path, says]) => ({
      ...foundFile(`tasks/LK-${n}`, path, says),
      modifiedAt: on(day, hour, minute),
    })),
    fileCount: files.length,
    ...over,
  }),
});

/** Nine tasks and folders written in on two days, as a real notebook has them. */
const WRITTEN: readonly Written[] = [
  written(
    [26, 11, 42],
    [214, "Keep both when the same paragraph changed on two devices"],
    [["plan.md"], ["journal.md"], ["merge.html", "How two versions of a paragraph are merged"]],
    { fileCount: 14 },
  ),
  written([26, 11, 5], [0, ""], [["sync.html", "Which way to sync"], ["sources.md"]], {
    task: null,
    below: "research",
  }),
  written(
    [26, 9, 30],
    [207, "Say which device a kept paragraph came from"],
    [
      ["draw/a.html", "Three ways to name a device"],
      ["draw/b.html", "The one that was picked"],
      ["notes.md", "What people call their devices"],
      ["draw/c.html", "In a narrow window"],
      ["img/1.png"],
      ["img/2.png"],
    ],
  ),
  written([26, 8, 14], [198, "Move old notes to the new table"], [["plan.md"]]),
  written([26, 0, 3], [193, "One configuration"], [["log.md"], ["plan.md"]], { project: "quince" }),
  written([25, 23, 50], [190, "Try the new model"], [["shot.png"]], { project: null }),
  written([25, 16, 20], [186, "Say what changed since the last visit"], [["brief.md"]]),
  written([25, 12, 0], [0, ""], [["rules.md", "What every agent here reads"]], {
    task: null,
    below: "",
  }),
  written([25, 9, 41], [181, "Compare two laptops"], [["table.html", "Two laptops, compared"]]),
];

/** `rows` as a list read to its end, or what `over` makes of it. */
const listOf = (rows: readonly Written[], over: Partial<Paged<Written>> = {}) => ({
  rows,
  count: rows.length,
  next: null,
  more: "idle" as const,
  ...over,
});

type ShownProps = Partial<Omit<NotebookPageProps, "choices">> & {
  typed?: string;
  chosen?: Partial<NotebookChoices>;
};

function Shown({
  picked: first = "all",
  typed = "",
  shows = "latest",
  chosen,
  ...props
}: ShownProps) {
  const choices = useNotebookChoices();
  const [query, find] = useState(typed);
  const [isShown, show] = useState(shows);
  return (
    <div style={{ display: "flex", flexDirection: "column", height: "90vh" }}>
      <NotebookPage
        choices={{ ...choices, query, find, ...chosen }}
        picked={choices.picked ?? first}
        list={listOf(WRITTEN)}
        size={useSizeClass()}
        shows={isShown}
        onShow={show}
        onMore={nothing}
        known={TEN}
        now={NOW}
        {...props}
      />
    </div>
  );
}

const nothing = () => undefined;

const LARKSPUR = { project: "larkspur" };

const ofLarkspur = WRITTEN.filter(({ result }) => result.project === "larkspur");

/** What was written last in one project, and the way to every day. */
export const OneProject = () => (
  <Shown picked={LARKSPUR} list={listOf(ofLarkspur, { next: "more" })} />
);

/** The pages opened last, over what was written last. */
export const OpenedLast = () => (
  <Shown
    picked={LARKSPUR}
    list={listOf(ofLarkspur)}
    opened={{ files: OPENED, clear: () => Promise.resolve() }}
  />
);

const TITLES = [
  "Open a note at the line that was found",
  "Keep the menu open while a name is typed",
  "One size for every row",
  "Read a long note a part at a time",
];

const BUSY = Array.from({ length: 57 }, (_, n) =>
  written([26, 9, 28 - n], [192 - n, TITLES[n % TITLES.length] ?? ""], [["plan.md"]]),
);

/** A day with more than is drawn, which its number says. */
export const BusyDay = () => (
  <Shown list={listOf([...WRITTEN.slice(0, 3), ...BUSY, ...WRITTEN.slice(3)])} />
);

/** Every project, each row with its project's name. */
export const AllProjects = () => <Shown />;

/** Everything written, by day. */
export const ByDay = () => <Shown chosen={{ isAll: true }} />;

/** Pictures alone, of the last week. */
export const Narrowed = () => (
  <Shown chosen={{ kind: "picture", when: "week" }} list={listOf(WRITTEN.slice(5, 6))} />
);

/** Nothing of that kind. */
export const NothingFits = () => <Shown chosen={{ kind: "picture" }} list={listOf([])} />;

/** The days before couldn't be read. */
export const CantReadOn = () => (
  <Shown
    chosen={{ isAll: true }}
    list={listOf(WRITTEN, { next: "more", more: { why: "the daemon doesn't answer" } })}
  />
);

const RELOADING = {
  held: {
    sought: { find: "reload button", project: "larkspur" },
    found: answerOf(RELOAD, { elsewhere: [{ project: "quince", count: 2 }] }),
    at: NOW,
    turn: 0,
    isAllNames: false,
    called: new Map(),
    isReadOn: false,
  },
  isSearching: false,
  failure: null,
  again: nothing,
  readMore: undefined,
  moreNames: nothing,
  moreCalled: nothing,
};

/** Nothing of the kind and time chosen, and how many there are of any. */
export const FoundNoneOfThat = () => (
  <Shown
    picked={LARKSPUR}
    typed="reload button"
    chosen={{ kind: "picture", when: "week" }}
    results={
      <SearchResults
        searching={{
          ...RELOADING,
          held: {
            ...RELOADING.held,
            sought: { ...RELOADING.held.sought, kind: "picture", since: "2026-12-19" },
            found: answerOf([]),
          },
        }}
        fewer={[]}
        wider={12}
        now={NOW}
        onSeek={nothing}
      />
    }
  />
);

/** What a search found, in place of what was written. */
export const Found = () => (
  <Shown
    picked={LARKSPUR}
    typed="reload button"
    results={<SearchResults searching={RELOADING} fewer={null} now={NOW} onSeek={nothing} />}
  />
);

const LONG = WRITTEN.slice(0, 1).map((row) => ({
  ...row,
  isCut: true,
  result: {
    ...row.result,
    task: null,
    project: "a-project-with-a-name-that-is-longer-than-most-are",
    below: "research/of-the-second-year/by-hand",
    files: row.result.files.map((file) => ({
      ...file,
      path: `a-comparison-of-every-way-to-keep-two-devices-the-same/without-a-server/${file.path}`,
      says: file.says && `${file.says}, without a server and without asking which one is right`,
    })),
  },
}));

/** Names too long for a narrow room, of a notebook too large to list whole. */
export const LongNames = () => <Shown list={listOf(LONG)} known={[]} />;

/** No project made, and nothing written. */
export const Empty = () => <Shown list={listOf([])} known={[]} />;

const task = (n: number, title: string) => ({
  task: { id: wireId("task", n), shortId: `LK-${n}`, title },
});

/** A project with an open folder of tasks, one of them open, and a folder that tools fill. */
const SHELF = shelfOf(
  [
    "projects/larkspur/tasks/LK-214/pages/merge.html",
    "projects/larkspur/tasks/LK-214/plan.md",
    "projects/larkspur/tasks/LK-214/journal.md",
    "projects/larkspur/tasks/LK-207/notes.md",
    "projects/larkspur/tasks/LK-198/plan.md",
    "projects/larkspur/node_modules/a.js",
    "projects/larkspur/handoffs/2026-12-20.md",
    "projects/larkspur/playbook.md",
    "projects/larkspur/standing-decisions.md",
    "projects/quince/plan.md",
    "reading/list.md",
  ].map((path) => fileRow(path)),
  {
    "projects/larkspur": { project: "larkspur" },
    "projects/quince": { project: "quince" },
    "projects/larkspur/node_modules": { kind: "leftOut" },
    "projects/larkspur/tasks/LK-214": task(214, "Keep both when the same paragraph changed"),
    "projects/larkspur/tasks/LK-207": task(207, "Say which device a kept paragraph came from"),
    "projects/larkspur/tasks/LK-198": task(198, "Move old notes to the new table"),
  },
);

/** The page of what is `picked`, by its folders, with those `open` as the person left them. */
function ShownByFolder({ picked, open }: { picked: Picked; open: readonly string[] }) {
  const { open: keep } = useNotebookView();
  useLayoutEffect(() => keep(idOf(picked), open), [keep, picked, open]);
  return <Shown picked={picked} shows="folders" />;
}

const NONE: readonly string[] = [];
const OPEN = ["projects/larkspur/tasks/", "projects/larkspur/tasks/LK-214/"];

/** The folders of one project, in place of what was written last. */
export const Folders = () => (
  <FakeApp answer={levelsOf(SHELF)}>
    <ShownByFolder picked={LARKSPUR} open={OPEN} />
  </FakeApp>
);

/** Every project, each a folder, and what is in none. */
export const FoldersOfAll = () => (
  <FakeApp answer={levelsOf(SHELF)}>
    <ShownByFolder picked="all" open={NONE} />
  </FakeApp>
);

/** A notebook with nothing in it, by its folders. */
export const FoldersEmpty = () => (
  <FakeApp answer={levelsOf({ "": [] })}>
    <ShownByFolder picked="all" open={NONE} />
  </FakeApp>
);

/** Before it is read. */
export const Loading = () => (
  <Shown list={undefined}>
    <Skeleton label="Loading the notebook" delay={0} />
  </Shown>
);

/** What was read last stays where it can't be read again. */
export const Failed = () => (
  <Shown>
    <ErrorState message="Couldn't list the notebook: the daemon doesn't answer" />
  </Shown>
);
