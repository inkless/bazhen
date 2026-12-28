import { useState } from "react";
import { PageTree, type PageTreeRow } from "./PageTree.tsx";
import type { StoryMeta } from "./story-kit.tsx";

export default { title: "PageTree", component: PageTree } satisfies StoryMeta;

const page = (path: string, aside?: string): PageTreeRow => ({
  is: "page",
  id: path,
  label: path.slice(path.lastIndexOf("/") + 1),
  href: `/notebook/${path}`,
  ...(aside === undefined ? {} : { aside }),
});

const note = (folder: string, label: string): PageTreeRow => ({
  is: "note",
  id: `${folder} note`,
  label,
});

const ROWS: readonly PageTreeRow[] = [
  {
    is: "folder",
    id: "research/",
    label: "research",
    rows: [page("research/a.md")],
  },
  {
    is: "folder",
    id: "tasks/",
    label: "tasks",
    rows: [
      {
        is: "folder",
        id: "tasks/LK-214/",
        lead: "LK-214",
        label: "Keep both when the same paragraph changed on two devices",
        rows: [
          { is: "folder", id: "img/", label: "img", rows: [note("img/", "Only hidden files")] },
          { is: "off", id: "node_modules/", label: "node_modules", aside: "not shown" },
          page("tasks/LK-214/merge.html"),
          page("tasks/LK-214/plan.md"),
        ],
      },
      {
        is: "folder",
        id: "tasks/LK-207/",
        lead: "LK-207",
        label: "Say which device a kept paragraph came from",
        rows: [note("tasks/LK-207/", "Loading")],
      },
      { is: "action", id: "more", label: "Show 200 older", aside: "of 640" },
    ],
  },
  page("AGENTS.md", "2.1 KB · 1h ago"),
];

function Shown({ width, open: first }: { width: number; open: readonly string[] }) {
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set(first));
  return (
    <div style={{ inlineSize: width, maxInlineSize: "100%" }}>
      <PageTree
        label="Files"
        rows={ROWS}
        open={open}
        onOpenChange={setOpen}
        current="/notebook/tasks/LK-214/plan.md"
        onGo={() => undefined}
      />
    </div>
  );
}

/** Beside a page: opened at it, with a row of each kind. */
export const BesideAPage = () => (
  <Shown width={280} open={["tasks/", "tasks/LK-214/", "img/", "tasks/LK-207/"]} />
);

/** With the room for a whole page, and all of it closed. */
export const Closed = () => <Shown width={640} open={[]} />;
