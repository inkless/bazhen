import { Button, IconButton } from "@bazhen/web-ui/Button.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { Kbd } from "@bazhen/web-ui/Kbd.tsx";
import {
  type PointerEvent,
  type RefObject,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { useAppBindings } from "../../shell/keys/AppKeys.tsx";
import { chordFor, PROJECT_PLACES } from "../../shell/keys/table.ts";
import { useNewProject } from "../../shell/new-project.ts";
import { type Project, useProjects } from "../../shell/project.tsx";
import { mayBeDone, useLaunchActions } from "../../subjects/launch.ts";
import { type SavedProject, useProjectActions, useSavedProjects } from "../../subjects/projects.ts";
import { type Move, orderAfter, toPlace } from "./moves.ts";
import { messageOf } from "./program-words.ts";
import "./programs.css";
import "./project-order.css";

/**
 * The person's projects in their order, which the daemon keeps for every device, each to be moved
 * by its buttons or dragged by its handle, and the names agents run under that aren't projects
 * yet, each to be added. Nothing while there is neither.
 */
export function ProjectOrder() {
  const read = useSavedProjects();
  const { projects } = useProjects();
  const others = projects.filter(
    ({ savedId, agents }) => savedId === undefined && (agents[0]?.project ?? "") !== "",
  );
  if (read.status === "loading") return null;
  const saved = read.data ?? [];
  const failed = read.status === "error" ? read.error.message : null;
  if (failed === null && saved.length === 0 && others.length === 0) return null;
  return (
    <section className="programs" aria-labelledby="projects-heading">
      <h2 id="projects-heading">Projects</h2>
      {failed !== null && (
        <p role="alert" className="settings-problem">
          Your projects can&apos;t be shown: {failed}
        </p>
      )}
      {saved.length > 0 && <Order saved={saved} />}
      {failed === null && others.length > 0 && (
        <Others projects={others} isAfter={saved.length > 0} />
      )}
    </section>
  );
}

/** What the first nine have, said with the keys themselves while they are the defaults. */
function KeysHint() {
  const { keys } = useAppBindings();
  const areDefaults = PROJECT_PLACES.every(
    (place) => chordFor(`project.${place}`, keys) === `mod+${place}`,
  );
  if (!areDefaults) return <>The first nine have a key each, in the list of keyboard shortcuts.</>;
  return (
    <>
      The first nine have the keys <Kbd chord="mod+1" /> to <Kbd chord="mod+9" />
      <span className="project-order-elsewhere"> on a computer</span>.
    </>
  );
}

/** The order shown: the daemon's, with the moves it doesn't show yet. */
function useOrder(saved: readonly SavedProject[]) {
  const actions = useProjectActions();
  const [moves, setMoves] = useState<readonly Move[]>([]);
  const [problem, setProblem] = useState<{ readonly id: string; readonly text: string } | null>(
    null,
  );
  const [seen, setSeen] = useState(saved);
  /** Resolves once every move asked for has its answer, so they are done in the order asked. */
  const last = useRef(Promise.resolve());
  if (seen !== saved) {
    setSeen(saved);
    setMoves(moves.filter(({ isSettled }) => !isSettled));
  }
  const order = orderAfter(saved, moves);
  const move = (project: SavedProject, to: number) => {
    const { id, name } = project;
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
      const what = mayBeDone(error) ? `${name} may not have moved` : `${name} wasn't moved`;
      setProblem({ id, text: `${what}: ${messageOf(error)}` });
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

function Order({ saved }: { saved: readonly SavedProject[] }) {
  const { order, move, problem } = useOrder(saved);
  const [said, setSaid] = useState("");
  const [drag, setDrag] = useState<Drag | null>(null);
  const list = useRef<HTMLOListElement>(null);
  const pressed = useRef<Pressed | null>(null);
  const moveTo = (project: SavedProject, to: number) => {
    move(project, to);
    setSaid(`${project.name} is ${to + 1} of ${order.length}.`);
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
  readonly project: SavedProject;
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
  pressed,
  at,
  count,
  isDragged,
  landing,
  moveTo,
  onDrag,
  onDrop,
}: RowProps) {
  const { id, name, folder } = project;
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
      <span className="project-order-place">{at + 1}</span>
      <span className="project-order-name">
        {name}
        <span className="project-order-folder">{folder}</span>
      </span>
      <IconButton
        ref={up}
        variant="secondary"
        icon="chevron-up"
        aria-label={`Move ${name} up`}
        isDisabled={at === 0}
        onPress={step("up")}
      />
      <IconButton
        ref={down}
        variant="secondary"
        icon="chevron-down"
        aria-label={`Move ${name} down`}
        isDisabled={at === count - 1}
        onPress={step("down")}
      />
    </li>
  );
}

/** The names agents run under that aren't projects, which have no place to move from. */
function Others({
  projects,
  isAfter,
}: {
  projects: readonly Project[];
  /** Whether there are projects for these to come after. */
  isAfter: boolean;
}) {
  return (
    <>
      <p>
        Agents run under these names, which aren&apos;t projects of yours yet
        {isAfter && ", so they come after them"}. Add one to give it a place and a key.
      </p>
      <ul className="project-order">
        {projects.map((project) => (
          <Other key={project.id} project={project} />
        ))}
      </ul>
    </>
  );
}

function Other({ project }: { project: Project }) {
  const { name, agents } = project;
  const openNew = useNewProject();
  const launches = useLaunchActions();
  const [isPending, setPending] = useState(false);
  const reading = useRef<AbortController | null>(null);
  useEffect(() => () => reading.current?.abort(), []);
  const add = () => {
    if (openNew === null) return;
    const { signal } = (reading.current = new AbortController());
    setPending(true);
    void launches
      .projectOf(
        agents.map(({ id }) => id),
        signal,
      )
      .then(
        // The list may cut a long name.
        (facts) => ({ name: facts.name ?? name, folder: facts.folder ?? undefined }),
        () => ({ name }),
      )
      .then((start) => {
        if (signal.aborted) return;
        setPending(false);
        openNew(start);
      });
  };
  return (
    <li className="project-order-row">
      <span className="project-order-name">
        {name}
        <span className="project-order-folder">
          {agents.length} {agents.length === 1 ? "agent" : "agents"}
        </span>
      </span>
      {openNew !== null && (
        <Button aria-label={`Add ${name}`} isPending={isPending} onPress={add}>
          Add
        </Button>
      )}
    </li>
  );
}
