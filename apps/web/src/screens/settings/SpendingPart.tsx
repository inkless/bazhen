import { PageLink } from "../../shell/PageMessage.tsx";
import type { ReadSpending, Spending } from "../../subjects/spending.ts";
import { whenOf } from "../spending/SpendingPage.tsx";
import { headlineOf, notesOf } from "../spending/words.ts";
import "./preset-list.css";
import "./parts.css";
import "./spending-part.css";

const ESTIMATE = "Claude Code’s own estimate, not your bill";

/** What was spent, and what that amount is. */
function Told({ spending }: { spending: Spending }) {
  return (
    <>
      <span className="preset-list-title">{headlineOf(spending, whenOf(spending))}</span>
      <span className="preset-list-description">
        {spending.total.usdMicros > 0 ? ESTIMATE : notesOf(spending)[0]}
      </span>
    </>
  );
}

/**
 * What agents spent lately, and the way to the page that says on what. The daemon may take seconds
 * to add it up from a store it hasn't read lately, so the part is there before it, with its room.
 */
export function SpendingPart({ spending, failed }: ReadSpending) {
  return (
    <section className="settings-part" aria-labelledby="spending-heading">
      <h2 id="spending-heading">Spending</h2>
      <p>What your agents spend, by day, project and agent.</p>
      <ul className="preset-list">
        <li>
          <div className="spending-part-words">
            <span className="preset-list-words">
              {spending !== null && <Told spending={spending} />}
              {failed !== null && (
                <span role="alert" className="settings-problem">
                  Couldn't read what agents spent: {failed.why}
                </span>
              )}
              {spending === null && failed === null && (
                <span className="preset-list-description">Adding up the last 7 days…</span>
              )}
            </span>
            <span className="preset-list-words spending-part-room" aria-hidden="true">
              <span className="preset-list-title">7 days</span>
              <span className="preset-list-description">{ESTIMATE}</span>
            </span>
          </div>
          <PageLink to={{ name: "spending" }} label="Open Spending">
            Open
          </PageLink>
        </li>
      </ul>
    </section>
  );
}
