import { Button, IconButton } from "@bazhen/web-ui/Button.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import {
  type PointerEvent,
  type ReactNode,
  type RefObject,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import "./project-order.css";

/** One of a list the person puts in order. */
export interface OrderedRow {
  readonly id: string;
  readonly name: string;
  /** What is said of it under its name, on one line. */
  readonly says: ReactNode;
  /** What stands under that line, but not while the list is being reordered. */
  readonly below?: ReactNode;
  /** Opens its window; none for one that has nothing to change. */
  readonly onEdit?: (() => void) | undefined;
}

/** A row being dragged, and the place it would take. */
interface Drag {
  readonly id: string;
  readonly to: number;
}

interface OrderListProps {
  readonly rows: readonly OrderedRow[];
  /** How many of the first stay where they are, with none before them. */
  readonly fixed?: number;
  readonly isReordering: boolean;
  /** Puts the row of `id` at `to` of all of them, counted from 0. */
  readonly onMove: (id: string, to: number) => void;
}

/**
 * What the person puts in order. Each has its Edit, and while the list is being reordered, buttons
 * to move it and a handle to drag it by instead.
 */
export function OrderList({ rows, fixed = 0, isReordering, onMove }: OrderListProps) {
  const [said, setSaid] = useState("");
  const [drag, setDrag] = useState<Drag | null>(null);
  const list = useRef<HTMLOListElement>(null);
  const pressed = useRef<Pressed | null>(null);
  const moveTo = ({ id, name }: OrderedRow, to: number) => {
    onMove(id, to);
    setSaid(`${name}: place ${to + 1} of ${rows.length}.`);
  };
  const dragged = rows.findIndex(({ id }) => id === drag?.id);
  /** The side of the row at `at` that the dragged one would land on. */
  const landing = (at: number) => {
    if (drag === null || dragged === -1 || drag.to === dragged || at !== drag.to) return undefined;
    return drag.to < dragged ? "before" : "after";
  };
  /** The place a drag at `y` takes: past each other row whose middle is above it. */
  const placeAt = (y: number) =>
    Math.max(
      fixed,
      [...(list.current?.children ?? [])].filter((row, at) => {
        const { top, height } = row.getBoundingClientRect();
        return at !== dragged && top + height / 2 < y;
      }).length,
    );
  return (
    <>
      <ol ref={list} className="project-order">
        {rows.map((row, at) => (
          <Row
            key={row.id}
            row={row}
            isReordering={isReordering && at >= fixed}
            pressed={pressed}
            at={at}
            first={fixed}
            count={rows.length}
            isDragged={at === dragged}
            landing={landing(at)}
            moveTo={(to) => moveTo(row, to)}
            onDrag={(y) => setDrag({ id: row.id, to: y === null ? at : placeAt(y) })}
            onDrop={(y) => {
              setDrag(null);
              if (y !== null && placeAt(y) !== at) moveTo(row, placeAt(y));
            }}
          />
        ))}
      </ol>
      <p role="status" className="visually-hidden">
        {said}
      </p>
    </>
  );
}

const isHeld = (event: PointerEvent<HTMLElement>) =>
  event.currentTarget.hasPointerCapture(event.pointerId);

/** The button last pressed, of the row of `id`. */
interface Pressed {
  readonly id: string;
  readonly way: "up" | "down";
}

interface RowProps {
  readonly row: OrderedRow;
  readonly isReordering: boolean;
  /** The list's last press, whose row keeps focus as it moves. */
  readonly pressed: RefObject<Pressed | null>;
  readonly at: number;
  /** The first place it can take. */
  readonly first: number;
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
  row: { id, name, says, below, onEdit },
  isReordering,
  pressed,
  at,
  first,
  count,
  isDragged,
  landing,
  moveTo,
  onDrag,
  onDrop,
}: RowProps) {
  const up = useRef<HTMLButtonElement>(null);
  const down = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    if (pressed.current?.id !== id) return;
    const focused = document.activeElement;
    const isOurs = focused === up.current || focused === down.current;
    // A row that moves, or a button that goes off, may leave focus on nothing.
    if (!isOurs && focused !== null && focused !== document.body) return;
    const isUp = at === first ? false : at === count - 1 || pressed.current.way === "up";
    (isUp ? up : down).current?.focus();
  }, [id, pressed, at, first, count]);
  const step = (way: "up" | "down") => () => {
    pressed.current = { id, way };
    moveTo(way === "up" ? at - 1 : at + 1);
  };
  return (
    <li className="project-order-row" data-dragged={isDragged || undefined} data-landing={landing}>
      <div className="project-order-line">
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
          {says}
        </span>
        {!isReordering && onEdit !== undefined && (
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
              isDisabled={at === first}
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
      </div>
      {!isReordering && below}
    </li>
  );
}
