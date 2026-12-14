import { useState } from "react";
import { Case } from "../gallery/kit.tsx";
import type { StoryMeta } from "../gallery/gallery.ts";
import { Button } from "./Button.tsx";
import { LiveStatus } from "./LiveStatus.tsx";

export default { title: "LiveStatus", component: LiveStatus } satisfies StoryMeta;

const STATUSES = ["Connected", "Reconnecting…", "Taken over by another device"];

/** It draws nothing: a screen reader reads the status out a second after it last changed. */
export const Settling = () => {
  const [at, setAt] = useState(0);
  const text = STATUSES[at % STATUSES.length] ?? "";
  return (
    <Case label={`shown: ${text}`}>
      <Button onPress={() => setAt(at + 1)}>Change status</Button>
      <LiveStatus text={text} />
    </Case>
  );
};
