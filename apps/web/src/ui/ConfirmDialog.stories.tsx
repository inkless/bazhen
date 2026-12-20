import { ConfirmDialog } from "./ConfirmDialog.tsx";
import { Case, type StoryMeta } from "./story-kit.tsx";

export default { title: "ConfirmDialog", component: ConfirmDialog } satisfies StoryMeta;

const ignore = () => {};

export const Message = () => (
  <>
    <Case label="enabled">
      <ConfirmDialog
        trigger="Close agent"
        title="Close this agent?"
        message="Its terminal ends, and what it was doing stops."
        confirm="Close"
        onConfirm={ignore}
        destructive
        isDisabled={false}
      />
    </Case>
    <Case label="disabled">
      <ConfirmDialog
        trigger="Close agent"
        title="Close this agent?"
        message="Its terminal ends, and what it was doing stops."
        confirm="Close"
        onConfirm={ignore}
        destructive
        isDisabled
      />
    </Case>
  </>
);

export const ListBody = () => (
  <ConfirmDialog
    trigger="Close shells"
    title="Close three shells?"
    message={
      <ul>
        <li>build</li>
        <li>logs</li>
        <li>scratch</li>
      </ul>
    }
    confirm="Close all"
    onConfirm={ignore}
    isDisabled={false}
    destructive
  />
);
