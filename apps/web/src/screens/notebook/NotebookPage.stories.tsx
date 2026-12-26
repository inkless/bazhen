import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { Pressed, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useState } from "react";
import { FOLDERS, NOW, THIRTY, folderOf } from "../../subjects/notebook.fixture.ts";
import type { Picked } from "./folders.ts";
import { NotebookPage, type NotebookPageProps } from "./NotebookPage.tsx";

export default { title: "Notebook", component: NotebookPage } satisfies StoryMeta;

const TEN = [
  "larkspur",
  "field-notes",
  "quince",
  "harbour",
  "almanac",
  "teasel",
  "northwind",
  "copperleaf",
  "saltmarsh",
  "juniper",
];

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

/** The project picked from ten. */
export const Picking = () => (
  <Pressed names={["Folders of: All projects"]}>
    <Shown />
  </Pressed>
);

/** A file found by a part of its name. */
export const Finding = () => <Shown picked={{ project: "larkspur" }} typed="sync" />;

/** More files found than are shown. */
export const FindingMany = () => <Shown picked="all" typed="part" notebook={LARGE} />;

/** Nothing found. */
export const FindingNone = () => <Shown typed="invoice" />;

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
    <Skeleton label="Loading the notebook" />
  </Shown>
);

/** What was read last stays where it can't be read again. */
export const Failed = () => (
  <Shown>
    <ErrorState message="Can't list the notebook: the daemon doesn't answer" />
  </Shown>
);
