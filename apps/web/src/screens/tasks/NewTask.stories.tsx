import { Overlaid, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { StartAgentContext } from "../../shell/start-agent.ts";
import { FakeApp } from "../app.fixture.tsx";
import { SendDialog, type SendForm } from "./SendDialog.tsx";
import { taskAgent } from "./tasks.fixture.ts";

export default { title: "New task", component: SendDialog, overlay: true } satisfies StoryMeta;

const NOTHING = () => undefined;

const Opened = (form: Pick<SendForm, "title" | "asks"> & Partial<SendForm>) => (
  <FakeApp>
    <StartAgentContext value={NOTHING}>
      <Overlaid>
        <SendDialog
          agents={[taskAgent("lark-1"), taskAgent("fern-lead", { labels: { role: "lead" } })]}
          isPending={false}
          refused={null}
          forgetRefusal={NOTHING}
          onSend={NOTHING}
          isOpen
          onOpenChange={NOTHING}
          {...form}
        />
      </Overlaid>
    </StartAgentContext>
  </FakeApp>
);

const NEW = {
  title: "New task",
  asks: "What should be done?",
  hint: "The first line is its title.",
};

/** As it opens: Send waits for words, and for someone to send them to. */
export const Empty = () => <Opened {...NEW} />;

/** An ended task to be opened again, on the last agent on it, once that was refused. */
export const Again = () => (
  <Opened
    title="Open again"
    asks="What should change?"
    isOptional
    first="lark-1"
    refused="Its parent task has ended. Open that one again first."
  />
);
