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

/** Tabs that pan, but for the last, which stays at the end after the controls. */
export const LastApart = () => {
  const [selected, setSelected] = useState("tests");
  const names = ["agent", "changes", "tests", "pnpm dev", "cargo test"];
  return (
    <div style={{ maxWidth: 360 }}>
      <Tabs
        label="Views"
        items={[
          ...names.map((name) => ({ id: name, label: name })),
          { id: "details", label: "Details", isApart: true },
        ]}
        selected={selected}
        onSelect={setSelected}
        actions={
          <Button size="sm" variant="quiet" aria-label="New shell">
            +
          </Button>
        }
      >
        <p>{selected}</p>
      </Tabs>
    </div>
  );
};
