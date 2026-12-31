import type { ApprovalFiles, ApprovalInput } from "@bazhen/protocol/web";
import { Addressed } from "../../shell/Addressed.tsx";
import type { NeedRow } from "../../subjects/needs-you.ts";
import { AskedText } from "./AskedText.tsx";
import { kindOf, titleOf } from "./card-kinds.tsx";
import { spelled, spelledLines } from "./spelled.ts";

/**
 * What an open row is about. Only what an agent asks in its own words is drawn as text, with its
 * addresses links: what a person allows is read as it is, and not followed.
 */
export const Said = ({ row }: { row: NeedRow }) =>
  kindOf(row).isAsked ? (
    <AskedText text={row.summary} isCut={row.summaryCut} />
  ) : (
    <h2 className="need-summary" data-line={isLine(row) || undefined}>
      {told(row)}
    </h2>
  );

/** What a closed row was about, on its one line. */
export function SaidOnce({ row }: { row: NeedRow }) {
  if (!kindOf(row).isAsked) return told(row);
  const title = titleOf(row);
  return <Addressed text={title} isCut={row.summaryCut && title === row.summary} />;
}

/** A summary that isn't a question's, which shows that it is cut. */
const told = ({ summary, summaryCut }: NeedRow) =>
  summaryCut && !summary.endsWith("\u2026") ? `${summary}\u2026` : summary;

/** The files a request would change, one a line, then how many it would besides. */
function Files({ files }: { files: ApprovalFiles }) {
  const more = (files.total ?? files.names.length) - files.names.length;
  const named = files.names.length > 0;
  return (
    <>
      {named && (
        <ul className="need-files">
          {files.names.map((name, at) => (
            <li key={at}>
              <code>{spelled(name)}</code>
            </li>
          ))}
        </ul>
      )}
      {more > 0 && <p className="need-more">{moreFiles(more, named)}</p>}
    </>
  );
}

function moreFiles(count: number, named: boolean): string {
  const files = count === 1 ? "file" : "files";
  return named ? `and ${count} more ${files}` : `${count} ${files}`;
}

/** What a tool is called with, each by its name there. */
function Inputs({ inputs }: { inputs: readonly ApprovalInput[] }) {
  if (inputs.length === 0) return null;
  return (
    <dl className="need-inputs">
      {inputs.map(({ name, text, cut, loosens }) => (
        <div key={name} data-loosens={loosens || undefined}>
          <dt>{spelled(name)}</dt>
          <dd>
            <code>{spelledLines(text)}</code>
            {cut && <span className="need-more"> … cut short here</span>}
          </dd>
        </div>
      ))}
    </dl>
  );
}

/**
 * What an approval asks to do beside what its title says all of: what takes a guard away, then its
 * tool with its command, else the files it acts on, then what else the tool is called with.
 */
export function Detail({ row: { detail, summary, summaryCut } }: { row: NeedRow }) {
  if (detail === null) return null;
  const { tool, command, path, files, input } = detail;
  const titled = detail.titled && !summaryCut;
  const main = titled ? null : (command ?? (files === null ? path : null));
  // Beside a command nothing else names the path, but for a title that ends with it.
  const beside = command !== null && files === null && path !== null && !summary.endsWith(path);
  const isTold = detail.titled || summary.includes(tool);
  if (main === null && files === null && !beside && input.length === 0 && isTold) return null;
  return (
    <div className="need-detail">
      <Inputs inputs={input.filter((given) => given.loosens)} />
      {!titled && (
        <div>
          <span className="need-tool">{main === null ? tool : `${tool}  `}</span>
          {main !== null && <code>{spelledLines(main)}</code>}
        </div>
      )}
      {files !== null && <Files files={files} />}
      {beside && <Inputs inputs={[{ name: "path", text: path, cut: false, loosens: false }]} />}
      <Inputs inputs={input.filter((given) => !given.loosens)} />
    </div>
  );
}

/** Why, in the agent's own words, said to be so: a harmless sentence can stand by any command. */
export function Claim({ row: { detail } }: { row: NeedRow }) {
  if (detail === null || detail.says === null) return null;
  return <p className="need-note">The agent says: {spelled(detail.says)}</p>;
}

/** Whether a row's title is a shell's line, whose letters have to be told apart. */
const isLine = ({ detail }: NeedRow) =>
  detail !== null && detail.command !== null && detail.path === null;

/** Where all of what a row is about can be read. */
function whereWhole(row: NeedRow): string {
  const { detail, summaryCut } = row;
  const unnamed = detail?.files?.names.length === 0;
  if (unnamed && (summaryCut || detail.cut.some((field) => field !== "files")))
    return "This request is cut short here, and the files it would change are shown only in the agent's terminal. Read all of it there before you allow it.";
  if (unnamed)
    return "The files it would change are shown only in the agent's terminal. Read them there before you allow it.";
  return (
    kindOf(row).whole?.(row) ?? "This is cut short here. Read all of it in the agent's terminal."
  );
}

/** That the row doesn't show all of what it is about, so nobody allows what they haven't seen. */
export function CutShort({ row }: { row: NeedRow }) {
  if (!row.summaryCut && (row.detail === null || row.detail.cut.length === 0)) return null;
  return <p className="need-cut">{whereWhole(row)}</p>;
}

/** The one thing worth saying about a row besides its actions, if there is one. */
export function Note({ row }: { row: NeedRow }) {
  if (row.answersInTerminal)
    return <p className="need-note">Answer it in the agent&apos;s terminal.</p>;
  if (row.detail?.files != null && row.detail.path !== null)
    return (
      <p className="need-note">{`It also asks to write anywhere in ${spelled(row.detail.path)}. Allowing it here allows only this change.`}</p>
    );
  if (row.detail?.cwd != null)
    return <p className="need-note">{`Working directory ${row.detail.cwd}`}</p>;
  return null;
}
