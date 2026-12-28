import { SearchField } from "@bazhen/web-ui/SearchField.tsx";
import { type KeyboardEvent, type ReactNode, useRef, useState } from "react";
import { foundByName } from "../subjects/place.ts";
import "./project-switcher.css";

const STEPS = new Map([
  ["ArrowDown", 1],
  ["ArrowUp", -1],
]);

/** Moves focus by the arrows from the filter to the rows under it, among them, and back. */
function step(event: KeyboardEvent<HTMLElement>) {
  const by = STEPS.get(event.key);
  const isHeld = event.shiftKey || event.ctrlKey || event.altKey || event.metaKey;
  if (by === undefined || isHeld || event.nativeEvent.isComposing) return;
  const stops = [...event.currentTarget.querySelectorAll<HTMLElement>("input, .project-row")];
  const at = stops.findIndex((stop) => stop === event.target);
  const next = at < 0 ? undefined : stops[at + by];
  if (next === undefined) return;
  event.preventDefault();
  next.focus();
}

export interface ProjectListProps<P> {
  readonly projects: readonly P[];
  /** The id of the one chosen now. */
  readonly current: string;
  readonly onChoose: (project: P) => void;
  /** Whether a person can type at once. */
  readonly isFilterFocused: boolean;
  /** What is said of a project under its name, and at the end of its row. */
  readonly under?: (project: P) => ReactNode;
  readonly aside?: (project: P) => ReactNode;
}

/**
 * Projects to choose one from, narrowed by what is typed over them; Enter there chooses the first.
 * It goes in a dialog, which draws it only while it is open, so each opening starts with no filter.
 */
export function ProjectList<P extends { readonly id: string; readonly name: string }>({
  projects,
  current,
  onChoose,
  isFilterFocused,
  under,
  aside,
}: ProjectListProps<P>) {
  const [filter, setFilter] = useState("");
  const list = useRef<HTMLDivElement>(null);
  /** The list's height before anything was typed, so what is around it stays put as it narrows. */
  const [height, setHeight] = useState(0);
  const found = foundByName(projects, filter, ({ name }) => name);
  return (
    <div onKeyDownCapture={step}>
      <form
        className="project-filter"
        onSubmit={(event) => {
          event.preventDefault();
          const [first] = found;
          if (first !== undefined) onChoose(first);
        }}
      >
        <SearchField
          label="Filter projects"
          hideLabel
          placeholder="Filter projects"
          value={filter}
          onChange={(typed) => {
            if (filter === "") setHeight(list.current?.offsetHeight ?? 0);
            setFilter(typed);
          }}
          {...(isFilterFocused && { autoFocus: true })}
        />
      </form>
      <div ref={list} style={{ minBlockSize: height }}>
        {found.length === 0 ? (
          <p className="project-none">No project matches.</p>
        ) : (
          <ul className="project-list">
            {found.map((project) => (
              <li key={project.id}>
                <button
                  type="button"
                  className="project-row picks"
                  aria-current={project.id === current ? "true" : undefined}
                  onClick={() => onChoose(project)}
                >
                  <span className="project-row-name">
                    {project.name}
                    {under && <> {under(project)}</>}
                  </span>
                  {aside && <> {aside(project)}</>}
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </div>
  );
}
