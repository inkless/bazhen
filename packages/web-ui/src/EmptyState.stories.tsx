import { Button } from "./Button.tsx";
import { EmptyState } from "./EmptyState.tsx";
import { Case, type StoryMeta } from "./story-kit.tsx";

export default { title: "EmptyState", component: EmptyState } satisfies StoryMeta;

export const Plain = () => <EmptyState title="Nothing needs you." />;

export const WithNext = () => (
  <>
    <Case label="text">
      <EmptyState title="Nothing needs you.">
        Approvals and questions from your agents show here.
      </EmptyState>
    </Case>
    <Case label="action">
      <EmptyState title="No agents yet.">
        <Button variant="primary">New agent</Button>
      </EmptyState>
    </Case>
  </>
);
