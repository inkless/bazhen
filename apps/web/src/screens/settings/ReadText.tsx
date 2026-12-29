import { useEffect, useMemo, useRef, useState } from "react";
import { changedParts, type DiffLine, lineDiff, type Skipped } from "./line-diff.ts";
import "./programs.css";

/** The unchanged lines shown on each side of a change. */
const CONTEXT = 3;

/** Whether what `end` follows has been scrolled to its end, clear of the `foot` over it. */
export function useSeen(foot: { readonly current: HTMLElement | null }) {
  const end = useRef<HTMLDivElement>(null);
  const [seen, setSeen] = useState(false);
  useEffect(() => {
    const mark = end.current;
    if (mark === null) return undefined;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) setSeen(true);
      },
      {
        root: mark.closest(".sheet-body"),
        rootMargin: `0px 0px -${foot.current?.offsetHeight ?? 0}px 0px`,
      },
    );
    observer.observe(mark);
    return () => observer.disconnect();
  }, [foot]);
  return { end, seen };
}

export const seconds = (count: number) => `${count} ${count === 1 ? "second" : "seconds"}`;

/** One thing about a program, and what it was when it was confirmed, if that differs. */
export function Fact({
  name,
  now,
  was = now,
}: {
  name: string;
  now: string;
  was?: string | undefined;
}) {
  return (
    <div>
      <dt>{name}</dt>
      <dd>
        {now}
        {was !== now && <span className="program-was"> (was {was})</span>}
      </dd>
    </div>
  );
}

const SIGNS = { same: " ", removed: "-", added: "+" };

export function Changes({ before, after }: { before: string; after: string }) {
  const parts = useMemo(() => changedParts(lineDiff(before, after), CONTEXT), [before, after]);
  return (
    <div className="program-text">
      {parts.map((part, at) => (
        <Part key={at} part={part} />
      ))}
    </div>
  );
}

function Part({ part }: { part: DiffLine | Skipped }) {
  if (part.kind === "skipped") {
    return (
      <div className="program-line" data-kind="skipped">
        {part.count} unchanged {part.count === 1 ? "line" : "lines"}
      </div>
    );
  }
  return (
    <div className="program-line" data-kind={part.kind}>
      <span className="program-sign">{SIGNS[part.kind]}</span>
      <span>{part.text}</span>
    </div>
  );
}
