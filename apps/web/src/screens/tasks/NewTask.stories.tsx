import { Overlaid, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { FakeApp } from "../app.fixture.tsx";
import { taken } from "./forms.fixture.ts";
import { NewTaskDialog } from "./NewTask.tsx";
import { taskAgent } from "./tasks.fixture.ts";

export default { title: "New task", component: NewTaskDialog, overlay: true } satisfies StoryMeta;

/** As it opens: Create waits for a title and a brief. */
export const Empty = () => (
  <FakeApp answer={taken}>
    <Overlaid>
      <NewTaskDialog
        agents={[taskAgent("lark-1"), taskAgent("fern-2")]}
        isOpen
        onOpenChange={() => undefined}
      />
    </Overlaid>
  </FakeApp>
);
