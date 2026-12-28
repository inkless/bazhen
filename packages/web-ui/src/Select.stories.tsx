import { useState } from "react";
import { Button } from "./Button.tsx";
import { Dialog } from "./Dialog.tsx";
import { Select, type SelectChoice, type SelectProps } from "./Select.tsx";
import { StatusChip } from "./StatusChip.tsx";
import { Case, type StoryMeta } from "./story-kit.tsx";

export default { title: "Select", component: Select, overlay: true } satisfies StoryMeta;

const SORTS: readonly SelectChoice[] = [
  { id: "recent", label: "Recent" },
  { id: "name", label: "Name" },
  { id: "status", label: "Status" },
];

const HARNESSES: readonly SelectChoice[] = [
  { id: "claude-code", label: "Claude Code" },
  { id: "codex", label: "Codex" },
  { id: "gateway", label: "gateway", note: "Claude Code", startsGroup: true },
  {
    id: "devbox",
    label: "devbox",
    note: "opencode",
    tag: <StatusChip tone="neutral" label="remote" />,
  },
  {
    id: "old-gateway",
    label: "old-gateway",
    problem: "Can't be used: old-wrapper isn't on the PATH agents start with.",
  },
];

const PROJECTS: readonly SelectChoice[] = Array.from({ length: 30 }, (_, i) => ({
  id: String(i),
  label: `project-${String(i + 1)}`,
  note: i % 3 === 0 ? "No agents running" : `${String(i + 1)} agents`,
}));

const FILTER: NonNullable<SelectProps<SelectChoice>["filter"]> = {
  label: "Filter projects",
  find: (choices, typed) => choices.filter(({ label }) => label.includes(typed)),
  none: "No project matches.",
};

type ShownProps = Pick<
  SelectProps<SelectChoice>,
  "label" | "choices" | "filter" | "defaultOpen" | "showLabel" | "isDisabled"
> & { first: string | null };

function Shown({ first, ...props }: ShownProps) {
  const [selected, setSelected] = useState(first);
  return (
    <Select
      {...props}
      placeholder="Choose a project"
      selected={selected}
      onSelect={({ id }) => setSelected(id)}
    />
  );
}

/** As in a page's head: the button alone, whose label is only read out. */
export const Open = () => <Shown label="Sort" choices={SORTS} first="recent" defaultOpen />;

/** As a form has them, none open: one chosen, none yet, and one that can't be used. */
export const Closed = () => (
  <>
    <Case label="chosen">
      <Shown label="Start with" showLabel choices={HARNESSES} first="devbox" />
    </Case>
    <Case label="none chosen yet">
      <Shown label="Project" showLabel choices={PROJECTS} first={null} />
    </Case>
    <Case label="disabled">
      <Shown label="Start with" showLabel choices={HARNESSES} first="codex" isDisabled />
    </Case>
  </>
);

function InDialog(props: ShownProps) {
  const [isOpen, setOpen] = useState(true);
  return (
    <Dialog
      title="Start an agent"
      width="wide"
      isOpen={isOpen}
      onOpenChange={setOpen}
      actions={<Button slot="close">Cancel</Button>}
    >
      <Shown {...props} />
      <p>What is under it stays where it is, and the dialog keeps its size.</p>
    </Dialog>
  );
}

/** Over a dialog: notes, a tag, a line between two groups, and one that says why it can't be used. */
export const Notes = () => (
  <InDialog label="Start with" showLabel choices={HARNESSES} first="codex" defaultOpen />
);

/** A list too long to look through, with the field that narrows it. */
export const Filtered = () => (
  <InDialog label="Project" showLabel choices={PROJECTS} filter={FILTER} first="4" defaultOpen />
);
