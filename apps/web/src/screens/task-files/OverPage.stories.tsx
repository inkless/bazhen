import { Pressed, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import type { ReactNode } from "react";
import { useSizeClass } from "../../shell/size.ts";
import { FakeApp } from "../app.fixture.tsx";
import { NOW } from "../fleet/fleet.fixture.ts";
import { OpenFile } from "./FileOf.tsx";
import { NotebookFileScreen } from "./NotebookFileScreen.tsx";
import { PLAN, fileAt, shelving } from "./task-files.fixture.ts";

export default {
  title: "List over a file",
  component: NotebookFileScreen,
  overlay: true,
} satisfies StoryMeta;

/** More files than the list has the height for, the open one far down in it. */
const FILES = [
  ...Array.from({ length: 34 }, (_, i) => fileAt(`handoffs/handoff-${i + 1}.md`)),
  fileAt("plan.md"),
  fileAt("a-comparison-of-three-carts/before-and-after-the-second-try.md"),
];
const PLAN_AT = 34;

const answer = shelving(FILES, { "plan.md": PLAN });

/** A room as narrow as Details, at the window's right edge as they are, `press` pressed in it. */
const InDetails = ({ press, children }: { press: string; children: ReactNode }) => (
  <FakeApp answer={answer}>
    <Pressed names={[press]}>
      <div
        style={{
          display: "flex",
          flexDirection: "column",
          marginInlineStart: "auto",
          maxWidth: 372,
          height: "90vh",
        }}
      >
        {children}
      </div>
    </Pressed>
  </FakeApp>
);

const CHOOSE = "plan.md, choose another file";

/** The files of a folder, as an agent's Details list them. */
export const Files = () => {
  const size = useSizeClass();
  const file = FILES[PLAN_AT];
  if (file === undefined) return null;
  return (
    <InDetails press={CHOOSE}>
      <OpenFile
        list={{ files: FILES, more: false }}
        file={file}
        size={size}
        name="Sync conflicts"
        back={null}
        now={NOW}
      />
    </InDetails>
  );
};

/** The files as a tree, as the notebook lists them. */
export const Tree = () => (
  <InDetails press={CHOOSE}>
    <NotebookFileScreen path="tasks/LK-214/plan.md" size={useSizeClass()} now={NOW} />
  </InDetails>
);

/** The outline of a page. */
export const Outline = () => (
  <InDetails press="Outline">
    <NotebookFileScreen path="tasks/LK-214/plan.md" size={useSizeClass()} now={NOW} />
  </InDetails>
);
