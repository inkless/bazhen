import { useState } from "react";
import { Button } from "./Button.tsx";
import { Tabs } from "./Tabs.tsx";
import type { StoryMeta } from "./story-kit.tsx";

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

/** Tabs one under another, for a window with no height for a row of them. */
export const Vertical = () => {
  const [selected, setSelected] = useState<string>("fleet");
  return (
    <Tabs
      label="Views"
      items={ITEMS}
      selected={selected}
      onSelect={setSelected}
      orientation="vertical"
    >
      <p>The {selected} panel.</p>
    </Tabs>
  );
};

/** Tabs that close, their labels too long for the row, with controls after them. */
export const Closable = () => {
  const [items, setItems] = useState(() =>
    ["larkspur · pnpm dev", "tests · vitest --watch", "conflicts-resolve-without-a-reload"].map(
      (name) => ({ id: name, label: <span className="tab-label">{name}</span>, name }),
    ),
  );
  const [selected, setSelected] = useState("larkspur · pnpm dev");
  return (
    <div style={{ maxWidth: 480 }}>
      <Tabs
        label="Shells"
        items={items}
        selected={selected}
        onSelect={setSelected}
        onClose={(id) => setItems((all) => all.filter((item) => item.id !== id))}
        actions={<Button size="sm">+ Shell here</Button>}
      >
        <p>{selected}</p>
      </Tabs>
    </div>
  );
};
