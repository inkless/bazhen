import { Overlaid, ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { FakeApp, type FakeAppProps } from "../app.fixture.tsx";
import { rolesBusy, taken } from "./forms.fixture.ts";
import { NewTaskDialog } from "./NewTask.tsx";
import { taskAgent } from "./tasks.fixture.ts";

export default { title: "New task", component: NewTaskDialog, overlay: true } satisfies StoryMeta;

const Opened = ({ answer }: Required<Pick<FakeAppProps, "answer">>) => (
  <FakeApp answer={answer} roles={null}>
    <Overlaid>
      <NewTaskDialog
        agents={[taskAgent("lark-1"), taskAgent("fern-2")]}
        isOpen
        onOpenChange={() => undefined}
      />
    </Overlaid>
  </FakeApp>
);

/** As it opens: Create waits for a title and a brief. */
export const Empty = () => <Opened answer={taken} />;

/** Once the roles couldn't be read, with a button that reads them again. */
export const RolesFailed = () => (
  <ShownOnce selector=".task-problem">
    <Opened answer={rolesBusy} />
  </ShownOnce>
);
