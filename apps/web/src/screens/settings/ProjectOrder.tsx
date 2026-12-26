import { Button, IconButton } from "@bazhen/web-ui/Button.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { Kbd } from "@bazhen/web-ui/Kbd.tsx";
import { isApple } from "@bazhen/web-ui/keys.ts";
import {
  type PointerEvent,
  type RefObject,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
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
import { messageOf } from "./program-words.ts";
import "./programs.css";
import "./project-order.css";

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

/** A row being dragged, and the place it would take. */
interface Drag {
  readonly id: string;
  readonly to: number;
}

interface OrderProps {
  readonly rows: readonly ListedProject[];
  readonly home: string | null;
  readonly isReordering: boolean;
  readonly onEdit: (project: ListedProject) => void;
}

function Order({ rows, home, isReordering, onEdit }: OrderProps) {
  const { order, move, problem } = useOrder(rows);
  const [said, setSaid] = useState("");
  const [drag, setDrag] = useState<Drag | null>(null);
  const list = useRef<HTMLOListElement>(null);
  const pressed = useRef<Pressed | null>(null);
  const moveTo = (project: ProjectRow, to: number) => {
    move(project, to);
    setSaid(`${projectName(project.name)}: place ${to + 1} of ${order.length}.`);
  };
  const dragged = order.findIndex(({ id }) => id === drag?.id);
  /** The side of the row at `at` that the dragged one would land on. */
  const landing = (at: number) => {
    if (drag === null || dragged === -1 || drag.to === dragged || at !== drag.to) return undefined;
    return drag.to < dragged ? "before" : "after";
  };
  /** The place a drag at `y` takes: past each other row whose middle is above it. */
  const placeAt = (y: number) =>
    [...(list.current?.children ?? [])].filter((row, at) => {
      const { top, height } = row.getBoundingClientRect();
      return at !== dragged && top + height / 2 < y;
    }).length;
  return (
    <>
      <p>
        The order your projects are listed in, on every device. <KeysHint />
      </p>
      <ol ref={list} className="project-order">
        {order.map((project, at) => (
          <Row
            key={project.id}
            project={project}
            home={home}
            isReordering={isReordering}
            onEdit={() => onEdit(project)}
            pressed={pressed}
            at={at}
            count={order.length}
            isDragged={at === dragged}
            landing={landing(at)}
            moveTo={(to) => moveTo(project, to)}
            onDrag={(y) => setDrag({ id: project.id, to: y === null ? at : placeAt(y) })}
            onDrop={(y) => {
              setDrag(null);
              if (y !== null && placeAt(y) !== at) moveTo(project, placeAt(y));
            }}
          />
        ))}
      </ol>
      <p role="status" className="visually-hidden">
        {said}
      </p>
      {problem !== null && (
        <p role="alert" className="settings-problem">
          {problem}
        </p>
      )}
    </>
  );
}

const isHeld = (event: PointerEvent<HTMLElement>) =>
  event.currentTarget.hasPointerCapture(event.pointerId);

/** The button last pressed, of the project of `id`. */
interface Pressed {
  readonly id: string;
  readonly way: "up" | "down";
}

interface RowProps {
  readonly project: ProjectRow;
  readonly home: string | null;
  readonly isReordering: boolean;
  readonly onEdit: () => void;
  /** The list's last press, whose row keeps focus as it moves. */
  readonly pressed: RefObject<Pressed | null>;
  readonly at: number;
  readonly count: number;
  readonly isDragged: boolean;
  readonly landing: "before" | "after" | undefined;
  readonly moveTo: (to: number) => void;
  /** Told where the pointer is as it moves, from the top of the window; null as it goes down. */
  readonly onDrag: (y: number | null) => void;
  /** Told where it is let go; null for a drag given up. */
  readonly onDrop: (y: number | null) => void;
}

function Row({
  project,
  home,
  isReordering,
  onEdit,
  pressed,
  at,
  count,
  isDragged,
  landing,
  moveTo,
  onDrag,
  onDrop,
}: RowProps) {
  const { id, folder } = project;
  const name = projectName(project.name);
  const up = useRef<HTMLButtonElement>(null);
  const down = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    if (pressed.current?.id !== id) return;
    const focused = document.activeElement;
    const isOurs = focused === up.current || focused === down.current;
    // A row that moves, or a button that goes off, may leave focus on nothing.
    if (!isOurs && focused !== null && focused !== document.body) return;
    const isUp = at === 0 ? false : at === count - 1 || pressed.current.way === "up";
    (isUp ? up : down).current?.focus();
  }, [id, pressed, at, count]);
  const step = (way: "up" | "down") => () => {
    pressed.current = { id, way };
    moveTo(way === "up" ? at - 1 : at + 1);
  };
  return (
    <li className="project-order-row" data-dragged={isDragged || undefined} data-landing={landing}>
      {/* For a pointer alone: the buttons do the same from the keyboard and to a screen reader. */}
      {isReordering && (
        <span
          className="project-order-handle"
          aria-hidden="true"
          onPointerDown={(event) => {
            if (event.button !== 0) return;
            event.preventDefault();
            event.currentTarget.setPointerCapture(event.pointerId);
            onDrag(null);
          }}
          onPointerMove={(event) => {
            if (isHeld(event)) onDrag(event.clientY);
          }}
          onPointerUp={(event) => {
            if (isHeld(event)) onDrop(event.clientY);
          }}
          onPointerCancel={() => onDrop(null)}
          onLostPointerCapture={() => onDrop(null)}
        >
          <Icon name="grip-vertical" size="sm" />
        </span>
      )}
      <span className="project-order-place">{at + 1}</span>
      <span className="project-order-words">
        <span className="project-order-name">{name}</span>
        {project.name === "" ? (
          <span className="project-order-folder">Agents in none of your projects</span>
        ) : (
          <FolderLine folder={fromHome(folder, home)} />
        )}
      </span>
      {!isReordering && project.name !== "" && (
        <Button size="sm" aria-label={`Edit ${name}`} onPress={onEdit}>
          Edit
        </Button>
      )}
      {isReordering && (
        <span className="project-order-moves">
          <IconButton
            ref={up}
            variant="quiet"
            icon="chevron-up"
            aria-label={`Move ${name} up`}
            isDisabled={at === 0}
            onPress={step("up")}
          />
          <IconButton
            ref={down}
            variant="quiet"
            icon="chevron-down"
            aria-label={`Move ${name} down`}
            isDisabled={at === count - 1}
            onPress={step("down")}
          />
        </span>
      )}
    </li>
  );
}
