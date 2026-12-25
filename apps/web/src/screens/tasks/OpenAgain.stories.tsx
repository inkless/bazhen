import { Overlaid, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { OpenAgainDialog } from "./TaskActs.tsx";

export default {
  title: "Open again",
  component: OpenAgainDialog,
  overlay: true,
} satisfies StoryMeta;

const NOTHING = () => undefined;

const Opened = ({ refused = null }: { refused?: string | null }) => (
  <Overlaid>
    <OpenAgainDialog
      to="lark-1"
      isPending={false}
      refused={refused}
      forgetRefusal={NOTHING}
      onSend={NOTHING}
      isOpen
      onOpenChange={NOTHING}
    />
  </Overlaid>
);

/** As it opens. */
export const Empty = () => <Opened />;

/** Once it was refused. */
export const Refused = () => (
  <Opened refused="Its parent task has ended. Open that one again first." />
);
