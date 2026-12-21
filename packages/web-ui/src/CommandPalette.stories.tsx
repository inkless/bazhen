import { useState } from "react";
import { CommandPalette, type PaletteGroup } from "./CommandPalette.tsx";
import type { PaletteScope } from "./palette-scope.ts";
import type { StoryMeta } from "./story-kit.tsx";

export default {
  title: "CommandPalette",
  component: CommandPalette,
  overlay: true,
} satisfies StoryMeta;

const SCOPES: readonly PaletteScope[] = [
  { key: "actions", char: ">", word: "action", name: "Actions", what: "Actions and commands" },
  { key: "agents", char: "@", word: "agent", name: "Agents", what: "Agents in every project" },
  { key: "shells", char: "$", word: "shell", name: "Shells", what: "Shells, yours and agents'" },
];

const GROUPS: readonly PaletteGroup[] = [
  {
    id: "agents",
    label: "Agent",
    items: [
      {
        id: "lark-lead",
        label: "lark-lead",
        detail: "lark · Reviewing the sync PR's second round",
      },
      { id: "lark-worker", label: "lark-worker", detail: "lark · Writing the merge step's tests" },
      {
        id: "fern-reviewer-with-a-name-long-enough-to-be-cut",
        label: "fern-reviewer-with-a-name-long-enough-to-be-cut",
        detail: "fern · Waiting on CI for the last push, then reading the diff once more",
      },
    ],
  },
  {
    id: "shells",
    label: "Shell",
    items: [
      { id: "shell-1", label: "lark · pnpm test", detail: "with lark-worker" },
      { id: "shell-2", label: "notes", detail: "~/workspace/notes" },
    ],
  },
  {
    id: "actions",
    label: "Action",
    items: [
      { id: "needs-you", label: "Needs you", chord: "mod+i" },
      { id: "fleet.toggle", label: "Show or hide the fleet", chord: "mod+b" },
      { id: "shortcuts", label: "Keyboard shortcuts", chord: "mod+/" },
    ],
  },
];

/** The groups whose items' label or detail hold the query, in the scope asked for. */
function results(query: string, scope: PaletteScope | undefined): PaletteGroup[] {
  const wanted = query.trim().toLowerCase();
  return GROUPS.filter((group) => scope === undefined || group.id === scope.key).map((group) => ({
    ...group,
    items: group.items.filter((item) =>
      `${item.label} ${item.detail ?? ""}`.toLowerCase().includes(wanted),
    ),
  }));
}

/** Open as the story draws, with `query` typed, so its screenshot is the palette. */
function Open({ query }: { query?: string }) {
  const [isOpen, setOpen] = useState(true);
  const [picked, setPicked] = useState<string>();
  return (
    <>
      <output>picked: {picked ?? "nothing"}</output>
      <CommandPalette
        isOpen={isOpen}
        onOpenChange={setOpen}
        label="Go to"
        scopes={SCOPES}
        results={results}
        onAction={(id) => {
          setPicked(id);
          setOpen(false);
        }}
        apple={false}
        {...(query !== undefined && { defaultQuery: query })}
      />
    </>
  );
}

/** Nothing typed: every group, a long label and detail cut short, and each action's key. */
export const Everything = () => <Open />;

/** A query across every scope. */
export const Typed = () => <Open query="lark" />;

/** `@` typed: the Agents chip, and only agents. */
export const Scoped = () => <Open query="@" />;

/** `?` typed: the prefixes, each with its word. */
export const Prefixes = () => <Open query="?" />;

/** A query nothing matches. */
export const NothingMatches = () => <Open query="zzz" />;
