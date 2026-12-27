import { Pressed, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { FOLDERS, NOW, TEN } from "../../subjects/notebook.fixture.ts";
import { NotebookPage } from "./NotebookPage.tsx";

export default {
  title: "Notebook, picking",
  component: NotebookPage,
  overlay: true,
} satisfies StoryMeta;

/** The project picked from ten. */
export const Picking = () => (
  <Pressed names={["Folders of: All projects"]}>
    <div style={{ display: "flex", flexDirection: "column", height: "90vh" }}>
      <NotebookPage
        notebook={{ folders: [...FOLDERS], more: false }}
        known={TEN}
        now={NOW}
        picked="all"
        pick={() => undefined}
        query=""
        find={() => undefined}
      />
    </div>
  </Pressed>
);
