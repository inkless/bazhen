import { Button } from "@bazhen/web-ui/Button.tsx";
import { Dialog } from "@bazhen/web-ui/Dialog.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { SearchField } from "@bazhen/web-ui/SearchField.tsx";
import { useRef, useState } from "react";
import { flushSync } from "react-dom";
import { type Project, useProjects } from "./project.tsx";
import { navigate, useRoute } from "./router.tsx";
import "./project-switcher.css";

const agentsOf = ({ agents }: Project) =>
  `${agents.length} ${agents.length === 1 ? "agent" : "agents"}`;

const needing = ({ agents }: Project) => agents.filter((agent) => agent.needsYou).length;

/** The project, its agents and how many need the person, in words. */
function inWords(project: Project): string {
  const needs = needing(project);
  const parts = [project.name, agentsOf(project)];
  if (needs > 0) parts.push(`${needs} ${needs === 1 ? "needs" : "need"} you`);
  return parts.join(", ");
}

function Needs({ project }: { project: Project }) {
  const needs = needing(project);
  return needs === 0 ? null : <span className="project-needs">{needs}</span>;
}

export interface ProjectSwitcherProps {
  /** Whether a pick on an agent's page opens the picked project's first agent in its place. */
  readonly opensAgent: boolean;
}

/** The current project, and the way to another. It draws nothing while no project is known. */
export function ProjectSwitcher({ opensAgent }: ProjectSwitcherProps) {
  const { projects, current, pick } = useProjects();
  const route = useRoute();
  const button = useRef<HTMLButtonElement>(null);
  const [isOpen, setOpen] = useState(false);
  const [filter, setFilter] = useState("");
  if (current === undefined) return null;

  const wanted = filter.trim().toLowerCase();
  const found = projects.filter(({ name }) => name.toLowerCase().includes(wanted));
  const open = () => {
    // Not every browser gives a pressed button focus, and closing gives it back to what had it.
    button.current?.focus();
    setFilter("");
    setOpen(true);
  };
  const choose = (project: Project | undefined) => {
    if (project === undefined) return;
    flushSync(() => setOpen(false));
    button.current?.focus();
    pick(project.id);
    const [first] = project.agents;
    if (!opensAgent || route?.name !== "agent" || first === undefined) return;
    if (project.agents.every(({ id }) => id !== route.id))
      navigate({ name: "agent", id: first.id });
  };

  return (
    <div className="project-switcher">
      <Button
        ref={button}
        aria-label={`Project: ${inWords(current)}`}
        aria-haspopup="dialog"
        aria-expanded={isOpen}
        onPress={open}
      >
        <span className="project-switcher-name">{current.name}</span>
        <span className="project-switcher-count">{current.agents.length}</span>
        <Needs project={current} />
        <Icon name="chevron-down" size="sm" />
      </Button>
      <Dialog title="Switch project" isOpen={isOpen} onOpenChange={setOpen}>
        <form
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
                  aria-label={inWords(project)}
                  aria-current={project.id === current.id ? "true" : undefined}
                  onClick={() => choose(project)}
                >
                  <span className="project-row-mark">
                    {project.id === current.id && <Icon name="check" size="sm" />}
                  </span>
                  <span className="project-row-name">
                    {project.name}
                    <span className="project-row-agents">{agentsOf(project)}</span>
                  </span>
                  <Needs project={project} />
                </button>
              </li>
            ))}
          </ul>
        )}
      </Dialog>
    </div>
  );
}
