import { Button } from "@bazhen/web-ui/Button.tsx";
import { Kbd } from "@bazhen/web-ui/Kbd.tsx";
import { isApple } from "@bazhen/web-ui/keys.ts";
import { useEffect, useRef, useState } from "react";
import { isDesktop } from "../../host/host.ts";
import { useAppBindings } from "../../shell/keys/AppKeys.tsx";
import { chordFor, defaultBindings, PROJECT_PLACES } from "../../shell/keys/table.ts";
import { useNewProject } from "../../shell/new-project.ts";
import { projectName } from "../../shell/project.tsx";
import { mayBeDone } from "../../subjects/launch.ts";
import {
  fromHome,
  type ListedProject,
  type ProjectRow,
  useHomeFolder,
  useProjectActions,
  useProjectRows,
} from "../../subjects/projects.ts";
import { EditProject } from "./EditProject.tsx";
import { FolderLine } from "./FolderLine.tsx";
import { type Move, orderAfter, toPlace } from "./moves.ts";
import { OrderList } from "./OrderList.tsx";
import { messageOf } from "./program-words.ts";
import "./programs.css";

/** The project whose window is open, or was last; `opening` tells one opening from the next. */
interface Editing {
  readonly project: ListedProject;
  readonly isOpen: boolean;
  readonly opening: number;
}

/**
 * The way to a new project, and the person's projects in their order, which the daemon keeps for
 * every device, No project among them. Each project has its Edit, and while the list is being
 * reordered, buttons to move it and a handle to drag it by instead.
 */
export function ProjectOrder() {
  const read = useProjectRows();
  const home = useHomeFolder();
  const openNew = useNewProject();
  const heading = useRef<HTMLHeadingElement>(null);
  const [wantsOrder, setWantsOrder] = useState(false);
  const [editing, setEditing] = useState<Editing | null>(null);
  const [forgotten, setForgotten] = useState(0);
  // A forgotten project's Edit, which would take focus back from its window, goes with it.
  useEffect(() => {
    if (forgotten > 0) heading.current?.focus();
  }, [forgotten]);
  if (read.status === "loading") return null;
  const rows = read.data ?? [];
  const failed = read.status === "error" ? read.error.message : null;
  const hasProject = rows.some(({ name }) => name !== "");
  const isReordering = wantsOrder && hasProject;
  const close = () => setEditing((now) => now && { ...now, isOpen: false });
  return (
    <section className="programs" aria-labelledby="projects-heading">
      <div className="project-order-head">
        <h2 ref={heading} id="projects-heading" tabIndex={-1}>
          Projects
        </h2>
        <span className="project-order-ways">
          {/* One button, so focus stays on it as it turns into the other. */}
          {hasProject && (
            <Button
              variant={isReordering ? "secondary" : "quiet"}
              onPress={() => setWantsOrder(!isReordering)}
            >
              {isReordering ? "Done" : "Reorder"}
            </Button>
          )}
          {openNew !== null && !isReordering && <Button onPress={openNew}>New project</Button>}
        </span>
      </div>
      {failed !== null && (
        <p role="alert" className="settings-problem">
          Your projects can&apos;t be shown: {failed}
        </p>
      )}
      {failed === null && !hasProject && (
        <p>A project is a name and a folder. Agents started in that folder are in it.</p>
      )}
      {hasProject && (
        <Order
          rows={rows}
          home={home}
          isReordering={isReordering}
          onEdit={(project) =>
            setEditing((last) => ({ project, isOpen: true, opening: (last?.opening ?? 0) + 1 }))
          }
        />
      )}
      {editing !== null && (
        <EditProject
          key={editing.opening}
          project={editing.project}
          home={home}
          isOpen={editing.isOpen}
          onClose={close}
          onForgotten={() => {
            setEditing(null);
            setForgotten((count) => count + 1);
          }}
        />
      )}
    </section>
  );
}

/** What the first nine have, said with the keys themselves while they are the defaults. */
function KeysHint() {
  const { keys } = useAppBindings();
  const defaults = defaultBindings(isApple(navigator.userAgent), isDesktop(navigator.userAgent));
  const shown = PROJECT_PLACES.map((place) => chordFor(`project.${place}`, keys));
  const areDefaults = PROJECT_PLACES.every(
    (place, at) => shown[at] === chordFor(`project.${place}`, defaults),
  );
  const first = shown[0];
  const last = shown.at(-1);
  if (!areDefaults || first === undefined || last === undefined) {
    return <>The first nine have a key each, in the list of keyboard shortcuts.</>;
  }
  return (
    <>
      The first nine have the keys <Kbd chord={first} /> to <Kbd chord={last} />
      <span className="project-order-elsewhere"> on a computer</span>.
    </>
  );
}

/** The order shown: the daemon's, with the moves it doesn't show yet. */
function useOrder(rows: readonly ListedProject[]) {
  const actions = useProjectActions();
  const [moves, setMoves] = useState<readonly Move[]>([]);
  const [problem, setProblem] = useState<{ readonly id: string; readonly text: string } | null>(
    null,
  );
  const [seen, setSeen] = useState(rows);
  /** Resolves once every move asked for has its answer, so they are done in the order asked. */
  const last = useRef(Promise.resolve());
  if (seen !== rows) {
    setSeen(rows);
    setMoves(moves.filter(({ isSettled }) => !isSettled));
  }
  const order = orderAfter(rows, moves);
  const move = (project: ProjectRow, to: number) => {
    const { id } = project;
    const name = projectName(project.name);
    const before = toPlace(order, id, to);
    const key = actions.newKey();
    setProblem(null);
    setMoves((all) => [...all, { id, before, key, isSettled: false }]);
    const settle = () => {
      setMoves((all) => all.map((one) => (one.key === key ? { ...one, isSettled: true } : one)));
      // An earlier move of it that failed no longer matters.
      setProblem((now) => (now?.id === id ? null : now));
    };
    const fail = (error: unknown) => {
      setMoves((all) => all.filter((one) => one.key !== key));
      const what = mayBeDone(error) ? "The move may not have been made" : "Couldn't move it";
      setProblem({ id, text: `${name}: ${what}. ${messageOf(error)}` });
    };
    last.current = last.current.then(() => actions.move(id, before, key)).then(settle, fail);
  };
  return { order, move, problem: problem?.text ?? null };
}

interface OrderProps {
  readonly rows: readonly ListedProject[];
  readonly home: string | null;
  readonly isReordering: boolean;
  readonly onEdit: (project: ListedProject) => void;
}

function Order({ rows, home, isReordering, onEdit }: OrderProps) {
  const { order, move, problem } = useOrder(rows);
  return (
    <>
      <p>
        The order your projects are listed in, on every device. <KeysHint />
      </p>
      <OrderList
        rows={order.map((project) => ({
          id: project.id,
          name: projectName(project.name),
          says:
            project.name === "" ? (
              <span className="project-order-folder">Agents in none of your projects</span>
            ) : (
              <FolderLine folder={fromHome(project.folder, home)} />
            ),
          onEdit: project.name === "" ? undefined : () => onEdit(project),
        }))}
        isReordering={isReordering}
        onMove={(id, to) => {
          const project = order.find((one) => one.id === id);
          if (project !== undefined) move(project, to);
        }}
      />
      {problem !== null && (
        <p role="alert" className="settings-problem">
          {problem}
        </p>
      )}
    </>
  );
}
