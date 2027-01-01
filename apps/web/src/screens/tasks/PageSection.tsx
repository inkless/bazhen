import { type ReactNode, type Ref, useId } from "react";

export type PageSectionProps = {
  title: string;
  /** How many it lists, or how far they are, beside its title. */
  count?: ReactNode;
  /** The way to all of it, at the end of its heading's line. */
  more?: ReactNode;
  /** The level of its heading. */
  level?: 2 | 3 | 4;
  /** Given to what puts focus on it. */
  ref?: Ref<HTMLElement>;
  children: ReactNode;
};

/** A part of what is shown of a task or an agent, under its own small heading. */
export function PageSection({ title, count, more, level = 2, ref, children }: PageSectionProps) {
  const id = useId();
  const Heading = `h${level}` as const;
  return (
    <section ref={ref} className="task-part" aria-labelledby={id} tabIndex={ref ? -1 : undefined}>
      <header className="task-part-head">
        <Heading id={id}>{title}</Heading>
        {count !== undefined && <span>{count}</span>}
        {more}
      </header>
      {children}
    </section>
  );
}

export type RowsProps<T> = {
  rows: readonly T[];
  /** How many there are, shown or not; null when that can't be read. */
  count: number | null;
  /** Which end of the list is shown when it is cut short, and what it lists. */
  cut: readonly [end: string, what: string];
  /** The most of them to show, where what leads to the rest is beside them. */
  most?: number | undefined;
  /** Given to what puts focus on one of them. */
  ref?: Ref<HTMLUListElement>;
  /** Said where there are none. */
  empty?: string | undefined;
  /** Draws them apart from each other with no box around them, as texts to read. */
  plain?: boolean;
  children: (row: T) => ReactNode;
};

/** A section's rows, and how many there are when not all are shown. */
export function Rows<T extends { id: string }>({
  rows,
  count,
  cut,
  most,
  ref,
  empty,
  plain = false,
  children,
}: RowsProps<T>) {
  const [end, what] = cut;
  const more = most === undefined && count !== null && count > rows.length;
  return (
    <>
      {rows.length > 0 && (
        <ul ref={ref} className={plain ? "task-notes" : "task-rows"}>
          {rows.slice(0, most).map((row) => (
            <li key={row.id}>{children(row)}</li>
          ))}
        </ul>
      )}
      {rows.length === 0 && !more && empty !== undefined && <p>{empty}</p>}
      {more && <p>{`Only the ${end} ${rows.length} of ${count} ${what} are shown.`}</p>}
    </>
  );
}
