import { useState } from "react";
import { Case } from "../gallery/kit.tsx";
import type { StoryMeta } from "../gallery/gallery.ts";
import { Button } from "./Button.tsx";
import { Menu, type MenuEntry } from "./Menu.tsx";

export default { title: "Menu", component: Menu } satisfies StoryMeta;

const AGENT_ACTIONS: readonly MenuEntry[] = [
  { id: "rename", label: "Rename", chord: "mod+r" },
  {
    id: "copy-attach",
    label: "Copy attach command",
    icon: "copy",
    description: "To open it in a terminal of your own",
  },
  { id: "pin", label: "Pin to the top", icon: "pin" },
  { separator: true, id: "end" },
  { id: "relaunch", label: "Relaunch", isDisabled: true },
  { id: "close", label: "Close agent", icon: "trash-2", chord: "mod+alt+w" },
];

/** An agent's actions: icons, keys, a description, a line before the last group, one disabled. */
export const Actions = () => {
  const [picked, setPicked] = useState("nothing");
  return (
    <Case label={`picked: ${picked}`}>
      <Menu
        trigger={<Button>Agent</Button>}
        items={AGENT_ACTIONS}
        onAction={setPicked}
        apple={false}
        defaultOpen
      />
    </Case>
  );
};

/**
 * A chord an app's key map refuses, as a daemon of another version may serve: its item is drawn
 * without it, and the menu works.
 */
export const RefusedChord = () => {
  const [picked, setPicked] = useState("nothing");
  return (
    <Case label={`picked: ${picked}`}>
      <Menu
        trigger={<Button>Shell</Button>}
        items={[
          { id: "new", label: "New shell", chord: "mod+t" },
          { id: "close", label: "Close shell", chord: "mod+shift+w" },
        ]}
        onAction={setPicked}
        apple={false}
        defaultOpen
      />
    </Case>
  );
};

const SORTS = [
  { id: "recent", label: "Recent" },
  { id: "name", label: "Name" },
  { id: "status", label: "Status" },
] as const;

export const Choice = () => {
  const [sort, setSort] = useState<string>("recent");
  const label = SORTS.find((s) => s.id === sort)?.label ?? sort;
  return (
    <Menu
      trigger={<Button>Sort: {label}</Button>}
      items={SORTS}
      selectedKey={sort}
      onSelectionChange={setSort}
      defaultOpen
    />
  );
};
