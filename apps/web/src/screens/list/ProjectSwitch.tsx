import { Button } from "@bazhen/web-ui/Button.tsx";
import { Dialog } from "@bazhen/web-ui/Dialog.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { useRef, useState } from "react";
import { flushSync } from "react-dom";
import { ProjectList } from "../../shell/ProjectList.tsx";
import { isTouch } from "../../terminal/font-size.ts";

/** What stands for every project, which is no project's id. */
export const ALL = "all";

const EVERY = { id: ALL, name: "All projects" };

export type ProjectSwitchProps = {
  /** What its dialog asks, as it changes the page alone: "Show tasks of". */
  title: string;
  /** The projects to choose from, and No project, in the person's order. */
  projects: readonly { readonly id: string; readonly name: string }[];
  selected: string;
  onSelect: (id: string) => void;
};

/** Which project's part of the page is shown, or all of it; nothing where there is no choice. */
export function ProjectSwitch({ title, projects, selected, onSelect }: ProjectSwitchProps) {
  const button = useRef<HTMLButtonElement>(null);
  const [isOpen, setOpen] = useState(false);
  if (projects.length < 2) return null;
  const current = projects.find(({ id }) => id === selected) ?? EVERY;
  return (
    <div className="project-switcher">
      <Button
        ref={button}
        aria-haspopup="dialog"
        aria-expanded={isOpen}
        onPress={() => {
          // Not every browser gives a pressed button focus, and closing gives it back to what had it.
          button.current?.focus();
          setOpen(true);
        }}
      >
        <span className="visually-hidden">Project: </span>
        <span className="project-switcher-name">{current.name}</span>
        <Icon name="chevron-down" size="sm" />
      </Button>
      <Dialog title={title} isOpen={isOpen} onOpenChange={setOpen}>
        {/* A phone's keyboard would cover the list it is there to narrow. */}
        <ProjectList
          projects={[EVERY, ...projects]}
          current={current.id}
          isFilterFocused={!isTouch()}
          onChoose={({ id }) => {
            flushSync(() => setOpen(false));
            button.current?.focus();
            onSelect(id);
          }}
        />
      </Dialog>
    </div>
  );
}
