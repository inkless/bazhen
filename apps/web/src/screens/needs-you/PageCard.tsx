import { Icon } from "@bazhen/web-ui/Icon.tsx";
import type { AskedPageRow } from "../../subjects/asked-pages.ts";
import { useAnswersTo } from "../../subjects/page-answers.ts";
import { placeOf } from "../../subjects/task-files.ts";
import "./page-card.css";

/** What the page asks that a question is about: which of it is answered, and what is picked here. */
export function PageCard({ page }: { page: AskedPageRow }) {
  const { decisionCount: all, answeredCount: answered, decisions } = page;
  const { given } = useAnswersTo(placeOf(page));
  const picked = [...given.values()].filter(
    ({ pick, words }) => pick !== null || words.trim() !== "",
  ).length;
  const more = all - answered - decisions.filter(({ isAnswered }) => !isAnswered).length;
  const count = all === 1 ? "1 decision on the page" : `${all} decisions on the page`;
  return (
    <div className="need-page">
      <p className="need-page-count">
        {answered === 0 ? count : `${answered} of ${all} answered`}
        {picked > 0 && (
          <span className="need-page-unsent">{`${picked} picked here, not sent yet`}</span>
        )}
      </p>
      <ol>
        {decisions.map(({ number, question, isAnswered }) => (
          <li key={number} data-answered={isAnswered || undefined}>
            <span className="need-page-mark">
              {isAnswered ? <Icon name="check" size="sm" label="Answered" /> : `${number}.`}
            </span>
            <span>{question}</span>
          </li>
        ))}
      </ol>
      {more > 0 && <p className="need-more">{`and ${more} more`}</p>}
    </div>
  );
}
