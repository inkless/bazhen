import { Button } from "./Button.tsx";
import { Landmark } from "./Landmark.tsx";
import { Case, type StoryMeta } from "./story-kit.tsx";

export default { title: "Landmark", component: Landmark } satisfies StoryMeta;

/** Three regions side by side: F6 moves focus from one to the next, Shift+F6 back. */
export const Regions = () => (
  <Case label="F6 moves between them">
    <Landmark as="nav" role="navigation" label="Fleet">
      <Button variant="quiet">Fleet</Button>
    </Landmark>
    {/* A region, not a main: the gallery's page already has its own main. */}
    <Landmark as="section" role="region" label="Centre">
      <Button variant="quiet">Centre</Button>
    </Landmark>
    <Landmark as="aside" role="complementary" label="Details">
      <Button variant="quiet">Details</Button>
    </Landmark>
  </Case>
);
