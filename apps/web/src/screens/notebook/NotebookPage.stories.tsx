import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useState } from "react";
import { FOLDERS, NOW, TEN, THIRTY, folderOf } from "../../subjects/notebook.fixture.ts";
import { answerOf, RELOAD } from "../../subjects/search.fixture.ts";
import { SearchResults } from "../search/SearchResults.tsx";
import type { Picked } from "./folders.ts";
import { NotebookPage, type NotebookPageProps } from "./NotebookPage.tsx";

export default { title: "Notebook", component: NotebookPage } satisfies StoryMeta;

const LARGE = { folders: [...THIRTY], more: true };

type ShownProps = Partial<Omit<NotebookPageProps, "query">> & { typed?: string };

function Shown({ picked: first = "all", typed = "", ...props }: ShownProps) {
  const [picked, pick] = useState<Picked>(first);
  const [query, find] = useState(typed);
  return (
    <div style={{ display: "flex", flexDirection: "column", height: "90vh" }}>
      <NotebookPage
        notebook={{ folders: [...FOLDERS], more: false }}
        known={TEN}
        now={NOW}
        {...props}
        {...{ picked, pick, query, find }}
      />
    </div>
  );
}

/** One project, its own folder first. */
export const OneProject = () => <Shown picked={{ project: "larkspur" }} />;

/** Every project, each folder after its project's name. */
export const AllProjects = () => <Shown />;

/** The tasks in no project, by their titles. */
export const NoProject = () => <Shown picked="none" />;

const nothing = () => undefined;

const RELOADING = {
  held: {
    sought: { find: "reload button", project: "larkspur" },
    found: answerOf(RELOAD, { elsewhere: [{ project: "quince", count: 2 }] }),
    at: NOW,
    turn: 0,
    unfolded: [],
    isReadOn: false,
  },
  isSearching: false,
  failure: null,
  again: nothing,
  readMore: undefined,
  unfold: nothing,
};

/** What a search found, in place of the folders. */
export const Found = () => (
  <Shown
    picked={{ project: "larkspur" }}
    typed="reload button"
    results={<SearchResults searching={RELOADING} fewer={null} now={NOW} onSeek={nothing} />}
  />
);

/** Thirty tasks of twenty files, of a notebook too large to list whole. */
export const Large = () => <Shown picked={{ project: "larkspur" }} notebook={LARGE} />;

const LONG = {
  folders: [
    folderOf(
      "a-project-with-a-name-that-is-longer-than-most-are",
      "research/of-the-second-year/by-hand",
      {
        "a-comparison-of-every-way-to-keep-two-devices-the-same-without-a-server.html": 5,
      },
    ),
  ],
  more: false,
};

/** Names too long for a narrow room. */
export const LongNames = () => <Shown notebook={LONG} known={[]} />;

/** No project made, and nothing written. */
export const Empty = () => <Shown notebook={{ folders: [], more: false }} known={[]} />;

/** Before it is read. */
export const Loading = () => (
  <Shown notebook={undefined}>
    <Skeleton label="Loading the notebook" delay={0} />
  </Shown>
);

/** What was read last stays where it can't be read again. */
export const Failed = () => (
  <Shown>
    <ErrorState message="Couldn't list the notebook: the daemon doesn't answer" />
  </Shown>
);
