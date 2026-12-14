import { useState } from "react";
import type { StoryMeta } from "../gallery/gallery.ts";
import { Tabs } from "./Tabs.tsx";

export default { title: "Tabs", component: Tabs } satisfies StoryMeta;

const ITEMS = [
  { id: "fleet", label: "Fleet" },
  { id: "inbox", label: "Inbox" },
  { id: "tasks", label: "Tasks" },
] as const;

export const Selected = () => {
  const [selected, setSelected] = useState<string>("fleet");
  return (
    <Tabs label="Views" items={ITEMS} selected={selected} onSelect={setSelected}>
      <p>The {selected} panel.</p>
    </Tabs>
  );
};
