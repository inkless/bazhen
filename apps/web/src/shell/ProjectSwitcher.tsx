import { Button } from "@bazhen/web-ui/Button.tsx";
import { isApple } from "@bazhen/web-ui/keys.ts";
import { Dialog } from "@bazhen/web-ui/Dialog.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { Kbd } from "@bazhen/web-ui/Kbd.tsx";
import { useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { useConnection } from "../subjects/connection.ts";
import { useAppBindings } from "./keys/AppKeys.tsx";
import { listenForHold } from "./keys/hold.ts";
import { behindModal } from "./keys/listen.ts";
import { chordFor, projectActionAt } from "./keys/table.ts";
import { type Shown, useProjects, useSwitchProject } from "./project.tsx";
import { ProjectList } from "./ProjectList.tsx";
import "./project-switcher.css";

/** What it says on each of the two buttons that open the form. */
const NEW_PROJECT = "+ New project";

const agentsWord = ({ agents }: Shown) => (agents.length === 1 ? " agent" : " agents");

/** How many of its agents need the person, a number alone on screen and in words to a reader. */
function Needs({ project }: { project: Shown }) {
  const needs = project.agents.filter((agent) => agent.needsYou).length;
  if (needs === 0) return null;
  return (
    <span className="project-needs">
      {needs}
      <span className="visually-hidden">{needs === 1 ? " needs you" : " need you"}</span>
    </span>
  );
}

/** The key that switches to a project at its place, as it is bound now. */
function PlaceKey({ project }: { project: Shown }) {
  const { keys } = useAppBindings();
  const action = projectActionAt(project.place);
  const chord = action && chordFor(action, keys);
  return chord === undefined ? null : (
    <span className="project-key">
      <Kbd chord={chord} />
    </span>
  );
}

const agentsIn = (project: Shown) => (
  <span className="project-row-agents">
    {project.agents.length === 0
      ? "No agents yet"
      : `${project.agents.length}${agentsWord(project)}`}
  </span>
);

const needsIn = (project: Shown) => <Needs project={project} />;

const needsAndKeyOf = (project: Shown) => (
  <>
    <Needs project={project} />
    <PlaceKey project={project} />
  </>
);

/**
 * The projects that have a key, each with it, while Mod alone is held. The same is in the
 * switcher's dialog, so a screen reader, whose own keys may hold Mod, isn't told of it.
 */
function HeldProjects({ offered, shown }: { offered: readonly Shown[]; shown: Shown }) {
  const { keys } = useAppBindings();
  const [isHeld, setHeld] = useState(false);
  useEffect(
    () =>
      listenForHold(
        { window, modalOpen: () => behindModal(document.getElementById("root")) },
        isApple(navigator.userAgent),
        setHeld,
      ),
    [],
  );
  const keyed = offered.filter(({ place }) => {
    const action = projectActionAt(place);
    return action !== undefined && chordFor(action, keys) !== undefined;
  });
  if (!isHeld || keyed.length === 0) return null;
  return (
    <ul className="project-list project-held" aria-hidden="true">
      {keyed.map((project) => (
        <li
          key={project.id}
          className="project-row picks"
          aria-current={project.id === shown.id ? "true" : undefined}
        >
          <span className="project-row-name">{project.name}</span>
          <Needs project={project} />
          <PlaceKey project={project} />
        </li>
      ))}
    </ul>
  );
}

/** The other way to switch, with Go to's key as it is bound now. */
function GoToToo() {
  const chord = chordFor("goto", useAppBindings().keys);
  return (
    <p className="project-foot">
      Go to{" "}
      {chord !== undefined && (
        <>
          (<Kbd chord={chord} />){" "}
        </>
      )}
      switches project too: type its name.
    </p>
  );
}

export interface ProjectSwitcherProps {
  /**
   * Whether it is a compact window's, where a pick leaves the page's agent open. Elsewhere it opens
   * the picked project's first one in its place, and each project shows its key.
   */
  readonly isCompact: boolean;
  /** Whether its dialog is open, which the shell keeps, as the projects' keys answer in it too. */
  readonly isOpen: boolean;
  readonly onOpenChange: (isOpen: boolean) => void;
  /** Opens the form that makes a project; without it nothing offers one. */
  readonly onNew?: (() => void) | undefined;
}

/**
 * What the rail shows, a project or all of them, and the way to another or to a new one. A compact
 * window, which shows no title, says there which computer it is of, where the person named it. With
 * no project and no agent at all, it is the way to make the first project; it draws nothing until
 * that is known.
 */
export function ProjectSwitcher({
  isCompact,
  isOpen,
  onOpenChange: setOpen,
  onNew,
}: ProjectSwitcherProps) {
  const { projects, all, shown } = useProjects();
  const offered = all === undefined ? projects : [all, ...projects];
  const { computer } = useConnection();
  const switchTo = useSwitchProject(!isCompact);
  const button = useRef<HTMLButtonElement>(null);
  const makeNew = () => {
    flushSync(() => setOpen(false));
    // The form gives focus back to what has it as it opens.
    button.current?.focus();
    onNew?.();
  };
  const choose = (project: Shown) => {
    flushSync(() => setOpen(false));
    button.current?.focus();
    switchTo(project);
  };
  if (shown === undefined) return null;
  if (
    onNew !== undefined &&
    projects.every(({ isNone, agents }) => isNone && agents.length === 0)
  ) {
    return (
      <div className="project-switcher">
        <Button ref={button} aria-haspopup="dialog" onPress={makeNew}>
          {NEW_PROJECT}
        </Button>
      </div>
    );
  }

  const open = () => {
    // Not every browser gives a pressed button focus, and closing gives it back to what had it.
    button.current?.focus();
    setOpen(true);
  };

  return (
    <div className="project-switcher">
      <Button ref={button} aria-haspopup="dialog" aria-expanded={isOpen} onPress={open}>
        <span className="visually-hidden">Project: </span>
        <span className="project-switcher-name">
          {isCompact && computer !== null && `${computer}: `}
          {shown.name}
        </span>{" "}
        <span className="project-switcher-count">
          {shown.agents.length}
          <span className="visually-hidden">{agentsWord(shown)}</span>
        </span>{" "}
        <Needs project={shown} />
        <Icon name="chevron-down" size="sm" />
      </Button>
      {!isCompact && <HeldProjects offered={offered} shown={shown} />}
      <Dialog
        title="Switch project"
        isOpen={isOpen}
        onOpenChange={setOpen}
        headAction={
          onNew && (
            <Button size="sm" onPress={makeNew}>
              {NEW_PROJECT}
            </Button>
          )
        }
      >
        <ProjectList
          projects={offered}
          current={shown.id}
          onChoose={choose}
          isFilterFocused
          under={agentsIn}
          aside={isCompact ? needsIn : needsAndKeyOf}
        />
        <GoToToo />
      </Dialog>
    </div>
  );
}
