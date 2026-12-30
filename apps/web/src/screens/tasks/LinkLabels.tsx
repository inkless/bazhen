import type { LinkLabel } from "@bazhen/protocol/web";
import { StatusChip } from "@bazhen/web-ui/StatusChip.tsx";
import { useLayoutEffect, useRef, useState } from "react";
import { watchLabels } from "./label-lines.ts";

/** The lines of labels that fold: the rest opens in place. */
const LINES = 3;

/** The room kept for "+7" after the last label shown. */
const BUTTON = 36;

/**
 * A link's labels up to three lines of them, and a button that shows the rest in place and folds
 * them again. `name` is what the link is called.
 */
export function FoldedLabels({ labels, name }: { labels: readonly LinkLabel[]; name: string }) {
  const within = useRef<HTMLSpanElement>(null);
  const [fit, setFit] = useState(labels.length);
  const [isOpen, setOpen] = useState(false);
  useLayoutEffect(() => {
    // They are laid out among what else the row says.
    const box = labels.length > 0 && within.current?.parentElement;
    return box ? watchLabels(box, ".task-outside-label", LINES, BUTTON, setFit) : undefined;
  }, [labels]);
  const left = labels.length - fit;
  return (
    <span ref={within} className="task-outside-labels">
      {labels.map(({ text, tone }, i) => (
        <span key={i} className="task-outside-label" hidden={!isOpen && i >= fit}>
          <StatusChip tone={tone} label={text} />
        </span>
      ))}
      {left > 0 && (
        <button
          type="button"
          className="task-outside-more"
          aria-expanded={isOpen}
          onClick={() => setOpen(!isOpen)}
        >
          {isOpen ? "Show less" : `+${left}`}
          <span className="visually-hidden">
            {isOpen ? ` of ${name}` : ` more labels of ${name}`}
          </span>
        </button>
      )}
    </span>
  );
}
