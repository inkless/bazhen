import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useEffect } from "react";
import { openOver } from "../../shell/router.tsx";
import { useSizeClass } from "../../shell/size.ts";
import { FakeApp } from "../app.fixture.tsx";
import { NOW } from "../fleet/fleet.fixture.ts";
import { NotebookFileScreen } from "./NotebookFileScreen.tsx";
import { PictureOver } from "./PictureOver.tsx";
import { PICTURE, fileAt, shelving } from "./task-files.fixture.ts";

export default {
  title: "Picture over a page",
  component: PictureOver,
  overlay: true,
} satisfies StoryMeta;

const answer = shelving(
  [
    fileAt("shots.md"),
    fileAt("before.png", { bytes: PICTURE.size }),
    fileAt("after.png", { bytes: 40 }),
  ],
  {
    "shots.md":
      "# The cart, before and after\n\nAs the page is now:\n\n![An empty cart](before.png)\n\n" +
      "And [as it will be](after.png).\n",
    "before.png": PICTURE,
    "after.png": PICTURE.slice(0, 40),
  },
);

const Over = ({ picture }: { picture: string }) => {
  useEffect(() => openOver(`tasks/LK-214/${picture}`), [picture]);
  return (
    <FakeApp answer={answer}>
      <div style={{ display: "flex", flexDirection: "column", height: "90vh" }}>
        <NotebookFileScreen path="tasks/LK-214/shots.md" size={useSizeClass()} now={NOW} />
      </div>
    </FakeApp>
  );
};

/** Whole in the window, over the page that links to it. */
export const Whole = () => <Over picture="before.png" />;

/** One that ends before anything of it can be drawn. */
export const Damaged = () => <Over picture="after.png" />;
