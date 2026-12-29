import { PageLink } from "../../shell/PageMessage.tsx";
import type { ReadSpending, Spending } from "../../subjects/spending.ts";
import { whenOf } from "../spending/SpendingPage.tsx";
import { headlineOf, notesOf } from "../spending/words.ts";
import "./preset-list.css";
import "./programs.css";

/** What was spent, and what that amount is. */
function Told({ spending }: { spending: Spending }) {
  const isPriced = spending.total.usdMicros > 0;
  return (
    <>
      <span className="preset-list-title">{headlineOf(spending, whenOf(spending))}</span>
      <span className="preset-list-description">
        {isPriced ? "Claude Code’s own estimate, not your bill" : notesOf(spending)[0]}
      </span>
    </>
  );
}

/** What agents spent lately, and the way to the page that says on what. */
export function SpendingPart({ spending, failed }: ReadSpending) {
  if (spending === null && failed === null) return null;
  return (
    <section className="programs" aria-labelledby="spending-heading">
      <h2 id="spending-heading">Spending</h2>
      <p>What your agents spend, by day, project and agent.</p>
      <ul className="preset-list">
        <li>
          <span className="preset-list-words">
            {spending !== null && <Told spending={spending} />}
            {failed !== null && (
              <span role="alert" className="settings-problem">
                Couldn't read what agents spent: {failed.why}
              </span>
            )}
          </span>
          <PageLink to={{ name: "spending" }} label="Open Spending">
            Open
          </PageLink>
        </li>
      </ul>
    </section>
  );
}
