import { Overlaid, ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { type ReactNode, useEffect, useRef } from "react";
import { ProjectsProvider } from "../../shell/project.tsx";
import { FakeApp } from "../app.fixture.tsx";
import { NewProject } from "./NewProject.tsx";

export default {
  title: "New project",
  component: NewProject,
  overlay: true,
} satisfies StoryMeta;

const folder = (path: string) => ({ id: path, folder: path, usedAt: "2026-12-20T10:00:00Z" });

const FOLDERS = {
  fields: { folderCount: 2, tooLongCount: 0 },
  lists: { folders: [folder("~/src/fernhill"), folder("~/src/notes-site")] },
};
const LETTERS = { at: 1, body: { fields: { prefix: "WL" }, lists: {} } };

const LOOK_EVERY_MS = 50;

/** Types `text` in the first field of the form among `children`, once it is drawn. */
function Named({ text, children }: { text: string; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const look = setInterval(() => {
      const input = box.current?.querySelector("input");
      if (input == null) return;
      clearInterval(look);
      // Past React's own setter on the element, which would hide the change from it.
      Reflect.set(HTMLInputElement.prototype, "value", text, input);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    }, LOOK_EVERY_MS);
    return () => clearInterval(look);
  }, [text]);
  return <div ref={box}>{children}</div>;
}

const Opened = () => (
  <FakeApp
    answer={() => LETTERS}
    serve={({ view }) => (view === "recent_folders" ? { body: FOLDERS } : undefined)}
  >
    <ProjectsProvider>
      <Overlaid>
        <NewProject isOpen onOpenChange={() => undefined} onMade={() => undefined} />
      </Overlaid>
    </ProjectsProvider>
  </FakeApp>
);

/** As it opens: it waits for a name and a folder. */
export const Empty = () => <Opened />;

/** Named, with the letters its name gives. */
export const NamedOnce = () => (
  <ShownOnce selector='.new-project-letters[value="WL"]'>
    <Named text="willow">
      <Opened />
    </Named>
  </ShownOnce>
);
