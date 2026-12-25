import { Button } from "@bazhen/web-ui/Button.tsx";
import { isApple } from "@bazhen/web-ui/keys.ts";
import { Dialog } from "@bazhen/web-ui/Dialog.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { Kbd } from "@bazhen/web-ui/Kbd.tsx";
import { SearchField } from "@bazhen/web-ui/SearchField.tsx";
import { useEffect, useEffectEvent, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { useAppBindings } from "./keys/AppKeys.tsx";
import { listenForHold } from "./keys/hold.ts";
import { behindModal } from "./keys/listen.ts";
import { matchAppKey, typesText } from "./keys/match.ts";
import { chordFor, isProjectAction, projectActionAt } from "./keys/table.ts";
import { type Project, useProjects, useSwitchProject } from "./project.tsx";
import "./project-switcher.css";

/** What it says on each of the two buttons that open the form. */
const NEW_PROJECT = "+ New project";

const agentsWord = ({ agents }: Project) => (agents.length === 1 ? " agent" : " agents");

/** How many of its agents need the person, a number alone on screen and in words to a reader. */
function Needs({ project }: { project: Project }) {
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
function PlaceKey({ project }: { project: Project }) {
  const { keys } = useAppBindings();
  const action = projectActionAt(project.place);
  const chord = action && chordFor(action, keys);
  return chord === undefined ? null : (
    <span className="project-key">
      <Kbd chord={chord} />
    </span>
  );
}

/**
 * The projects that have a key, each with it, while Mod alone is held. The same is in the
 * switcher's dialog, so a screen reader, whose own keys may hold Mod, isn't told of it.
 */
function HeldProjects({ current }: { current: Project }) {
  const { projects } = useProjects();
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
  const keyed = projects.filter(({ place }) => {
    const action = projectActionAt(place);
    return action !== undefined && chordFor(action, keys) !== undefined;
  });
  if (!isHeld || keyed.length === 0) return null;
  return (
    <ul className="project-list project-held" aria-hidden="true">
      {keyed.map((project) => (
        <li
          key={project.id}
          className="project-row"
          data-current={project.id === current.id ? "" : undefined}
        >
          <span className="project-row-name">{project.name}</span>
          <Needs project={project} />
          <PlaceKey project={project} />
        </li>
      ))}
    </ul>
  );
}

/** While the dialog is open: a project's key picks it there, as the app's keys wait on a modal. */
function useKeysInDialog(isOpen: boolean, pick: (project: Project | undefined) => void) {
  const { projects } = useProjects();
  const { keys } = useAppBindings();
  const pressed = useEffectEvent((event: KeyboardEvent) => {
    if (event.defaultPrevented) return;
    const typing = typesText(document.activeElement);
    const action = matchAppKey(event, keys, isApple(navigator.userAgent), typing);
    if (action === null || !isProjectAction(action)) return;
    event.preventDefault();
    event.stopPropagation();
    if (!event.repeat) pick(projects.find(({ place }) => projectActionAt(place) === action));
  });
  useEffect(() => {
    if (!isOpen) return undefined;
    const listener = (event: KeyboardEvent) => pressed(event);
    window.addEventListener("keydown", listener, { capture: true });
    return () => window.removeEventListener("keydown", listener, { capture: true });
  }, [isOpen]);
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
  /** Opens the form that makes a project; without it nothing offers one. */
  readonly onNew?: (() => void) | undefined;
}

/**
 * The current project, and the way to another or to a new one. With no project at all, it is the
 * way to make the first; it draws nothing until that is known.
 */
export function ProjectSwitcher({ isCompact, onNew }: ProjectSwitcherProps) {
  const { projects, current, isRead } = useProjects();
  const switchTo = useSwitchProject(!isCompact);
  const button = useRef<HTMLButtonElement>(null);
  const [isOpen, setOpen] = useState(false);
  const [filter, setFilter] = useState("");
  const makeNew = () => {
    flushSync(() => setOpen(false));
    // The form gives focus back to what has it as it opens.
    button.current?.focus();
    onNew?.();
  };
  const choose = (project: Project | undefined) => {
    if (project === undefined) return;
    flushSync(() => setOpen(false));
    button.current?.focus();
    switchTo(project);
  };
  useKeysInDialog(isOpen, choose);
  if (current === undefined) {
    if (onNew === undefined || !isRead || projects.length > 0) return null;
    return (
      <div className="project-switcher">
        <Button ref={button} aria-haspopup="dialog" onPress={makeNew}>
          {NEW_PROJECT}
        </Button>
      </div>
    );
  }

  const wanted = filter.trim().toLowerCase();
  const found = projects.filter(({ name }) => name.toLowerCase().includes(wanted));
  const open = () => {
    // Not every browser gives a pressed button focus, and closing gives it back to what had it.
    button.current?.focus();
    setFilter("");
    setOpen(true);
  };

  return (
    <div className="project-switcher">
      <Button ref={button} aria-haspopup="dialog" aria-expanded={isOpen} onPress={open}>
        <span className="visually-hidden">Project: </span>
        <span className="project-switcher-name">{current.name}</span>{" "}
        <span className="project-switcher-count">
          {current.agents.length}
          <span className="visually-hidden">{agentsWord(current)}</span>
        </span>{" "}
        <Needs project={current} />
        <Icon name="chevron-down" size="sm" />
      </Button>
      {!isCompact && <HeldProjects current={current} />}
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
        <form
          className="project-filter"
          onSubmit={(event) => {
            event.preventDefault();
            choose(found[0]);
          }}
        >
          <SearchField
            label="Filter projects"
            hideLabel
            placeholder="Filter projects"
            value={filter}
            onChange={setFilter}
            autoFocus
          />
        </form>
        {found.length === 0 ? (
          <p className="project-none">No project matches.</p>
        ) : (
          <ul className="project-list">
            {found.map((project) => (
              <li key={project.id}>
                <button
                  type="button"
                  className="project-row"
                  aria-current={project.id === current.id ? "true" : undefined}
                  onClick={() => choose(project)}
                >
                  <span className="project-row-name">
                    {project.name}{" "}
                    <span className="project-row-agents">
                      {project.agents.length === 0
                        ? "No agents yet"
                        : `${project.agents.length}${agentsWord(project)}`}
                    </span>
                  </span>{" "}
                  <Needs project={project} />
                  {!isCompact && <PlaceKey project={project} />}
                </button>
              </li>
            ))}
          </ul>
        )}
        <GoToToo />
      </Dialog>
    </div>
  );
}
