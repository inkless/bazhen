import { Icon } from "@bazhen/web-ui/Icon.tsx";
import type { TextPiece } from "@bazhen/protocol/web";
import { Fragment, type ReactNode, useId, useMemo } from "react";
import { ChartsContext, useCharts } from "../task-files/charts/charts.ts";
import { Markdown } from "../task-files/Markdown.tsx";
import { readMarkdown } from "../task-files/page.ts";
import { withBreaks } from "./lines.ts";
import { filledIn, joined, split } from "./marks.ts";

/** A part of a text that Bazhen fills in, by what goes there. */
export const Mark = ({ children }: { readonly children: ReactNode }) => (
  <mark className="starts-mark">{children}</mark>
);

/** `text` with each part filled in drawn as a mark. */
const marked = (text: string): ReactNode =>
  split(text).map((part, i) =>
    part.isMark ? <Mark key={i}>{part.text}</Mark> : <Fragment key={i}>{part.text}</Fragment>,
  );

const none = () => undefined;

/** What an agent is told, as the Markdown it is; one too long to be drawn so, as it is written. */
export function Told({ pieces }: { readonly pieces: readonly TextPiece[] }) {
  const id = useId();
  const text = joined(pieces).trim();
  const page = useMemo(() => readMarkdown(withBreaks(text)), [text]);
  const { charts } = useCharts(page);
  if (page === undefined) return <pre className="starts-written">{marked(text)}</pre>;
  return (
    <ChartsContext value={charts}>
      <Markdown
        page={page}
        path=""
        idOf={(slug) => `${id}-${slug}`}
        routeTo={none}
        onHeading={(slug) => document.getElementById(`${id}-${slug}`)?.scrollIntoView()}
        under={2}
        textAs={marked}
      />
    </ChartsContext>
  );
}

interface FoldProps {
  readonly title: string;
  /** Whose words it holds, or when they are said. */
  readonly says: string;
  readonly pieces: readonly TextPiece[];
  /** What is filled in there, in place of each part's own name. */
  readonly fills?: string;
  readonly isOpen?: boolean;
  /** What to know of it, under the words. */
  readonly children?: ReactNode;
}

/** One part of an agent's text, which folds. Folded, it still says what Bazhen fills in there. */
export function Fold({ title, says, pieces, fills, isOpen = false, children }: FoldProps) {
  const filled = fills ?? filledIn(pieces);
  return (
    <details className="starts-fold" open={isOpen}>
      <summary>
        <Icon name="chevron-right" size="sm" />
        <b>{title}</b> <span>{says}</span>
        {filled !== null && (
          <>
            {" "}
            <Mark>{filled}</Mark>
          </>
        )}
      </summary>
      <div className="starts-fold-body">
        <Told pieces={pieces} />
        {children}
      </div>
    </details>
  );
}
