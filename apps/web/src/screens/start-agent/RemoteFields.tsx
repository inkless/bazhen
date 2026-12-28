import type { RemoteSession } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { SegmentedControl } from "@bazhen/web-ui/SegmentedControl.tsx";
import { type KeyboardEvent, useId } from "react";
import type { Asking } from "../../subjects/elsewhere.ts";
import { FirstStart } from "../agent/LauncherWords.tsx";
import { since } from "../fleet/line.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import { stepRows } from "../row-keys.ts";
import { Problem } from "./fields.tsx";
import type { RemoteChoice } from "./remote-choice.ts";
import type { StartWith } from "./start-with.ts";

export interface RemoteFieldsProps {
  readonly startWith: StartWith;
  readonly choice: RemoteChoice;
  readonly isDisabled: boolean;
  /** The label of the agent `id`, null for one the page doesn't know. */
  readonly labelOf: (id: string) => string | null;
  /** Leaves the form for the page of the agent `id`. */
  readonly onAgent: (id: string) => void;
  /** Has the launchers read again, as one that changed is refused until it is shown again. */
  readonly onAskAgain: () => void;
}

/** What a start on another computer asks for: a new session there, or which one to go on with. */
export function RemoteFields(props: RemoteFieldsProps) {
  const { startWith, choice, isDisabled } = props;
  const { launcher } = startWith;
  if (launcher === null) return null;
  if (!choice.isConnected) {
    return (
      <div className="start-agent-field start-agent-group start-agent-connect">
        <p className="start-agent-hint">
          <FirstStart launcher={launcher} action="Connect" /> It finds the opencode server on
          another computer, to list what is there.
        </p>
        <Button
          isDisabled={isDisabled}
          onPress={() => choice.change({ connected: launcher.digest })}
        >
          Connect
        </Button>
      </div>
    );
  }
  return (
    <div className="start-agent-group start-agent-remote">
      <SegmentedControl
        mode="tabs"
        label="Session"
        items={[
          { id: "new", label: "New session", isDisabled },
          { id: "existing", label: "Existing session", isDisabled },
        ]}
        selected={choice.tab}
        onSelect={(tab) => choice.change({ tab })}
      >
        <div className="start-agent-remote-fields">
          {choice.tab === "new" ? <NewSession {...props} /> : <ExistingSession {...props} />}
        </div>
      </SegmentedControl>
    </div>
  );
}

interface AskedProps {
  readonly asking: Asking<unknown>;
  /** What is said while it is asked. */
  readonly doing: string;
  /** What is said before why it failed. */
  readonly failed: string;
  readonly isDisabled: boolean;
  readonly onAskAgain: () => void;
}

/** How an ask of the other computer goes, and a way to ask again. */
function AskedOf({ asking, doing, failed, isDisabled, onAskAgain }: AskedProps) {
  const { read, askAgain } = asking;
  const id = useId();
  return (
    <>
      <p className="start-agent-hint" role="status">
        {read.status === "reading" ? doing : null}
      </p>
      <Problem
        id={id}
        why={read.status === "failed" ? `${failed}: ${failureOf(read.error)}` : null}
      />
      {read.status === "failed" && (
        <Button
          size="sm"
          isDisabled={isDisabled}
          onPress={() => {
            onAskAgain();
            askAgain();
          }}
        >
          Try again
        </Button>
      )}
    </>
  );
}

/** The most repositories offered beside the field. */
const MOST_OFFERED = 3;

function NewSession({ startWith, choice, isDisabled, onAskAgain }: RemoteFieldsProps) {
  const { name } = startWith;
  const { folder, repositories, change } = choice;
  const id = useId();
  const isWrong = folder !== "" && !folder.startsWith("/");
  const others = repositories.filter((one) => one !== folder).slice(0, MOST_OFFERED);
  return (
    <>
      <label className="start-agent-field">
        <span className="start-agent-label">Repository on {name}</span>
        <input
          className="start-agent-path"
          value={folder}
          placeholder="/…"
          readOnly={isDisabled}
          aria-invalid={isWrong}
          aria-describedby={isWrong ? id : undefined}
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          onChange={(event) => change({ folder: event.target.value })}
        />
      </label>
      <Problem id={id} why={isWrong ? "Give the whole path there, from / on." : null} />
      {others.length > 0 && (
        <div role="group" aria-label={`Repositories on ${name}`} className="start-agent-recent">
          <span aria-hidden="true">There</span>
          {others.map((one) => (
            <Button
              key={one}
              size="sm"
              isDisabled={isDisabled}
              onPress={() => change({ folder: one })}
            >
              {one}
            </Button>
          ))}
        </div>
      )}
      <AskedOf
        asking={choice.listing}
        doing={`Looking on ${name}…`}
        failed={`Couldn't look on ${name}`}
        isDisabled={isDisabled}
        onAskAgain={onAskAgain}
      />
      {folder !== "" && !isWrong && (
        <ModelThere
          startWith={startWith}
          choice={choice}
          isDisabled={isDisabled}
          onAskAgain={onAskAgain}
        />
      )}
    </>
  );
}

/** What a new session starts on when no model is picked. */
function defaultWords({ name, launcher }: StartWith, isOffered: boolean | null): string {
  const own = launcher?.models[0];
  if (own === undefined) return `Default is the model that opencode picks on ${name}.`;
  return isOffered === false
    ? `Default is ${own}, as config.toml says for ${name}, but it isn't offered there.`
    : `Default is ${own}, as config.toml says for ${name}.`;
}

type ModelThereProps = Pick<
  RemoteFieldsProps,
  "startWith" | "choice" | "isDisabled" | "onAskAgain"
>;

function ModelThere({ startWith, choice, isDisabled, onAskAgain }: ModelThereProps) {
  const { models, model, efforts, effort, change } = choice;
  const id = useId();
  const listed = models.read.status === "ready" ? models.read.found.models : null;
  const isOffered = (one: string | undefined) => listed && listed.some((of) => of.id === one);
  const names = (listed ?? []).map((one) => one.id);
  // The one picked is offered whatever the list says, so what shows is what a start asks for.
  const offered = model === null || names.includes(model) ? names : [model, ...names];
  return (
    <>
      <label className="start-agent-field">
        <span className="start-agent-label">Model</span>
        <select
          value={model ?? ""}
          disabled={isDisabled}
          aria-describedby={id}
          onChange={(event) => change({ model: event.target.value || null, effort: null })}
        >
          <option value="">Default</option>
          {offered.map((one) => (
            <option key={one} value={one}>
              {one}
            </option>
          ))}
        </select>
      </label>
      <p id={id} className="start-agent-hint">
        {model === null
          ? defaultWords(startWith, isOffered(startWith.launcher?.models[0]))
          : isOffered(model) === false && `${model} isn't offered in this folder.`}
      </p>
      {efforts.length > 0 && (
        <label className="start-agent-field">
          <span className="start-agent-label">Effort</span>
          <select
            value={effort ?? ""}
            disabled={isDisabled}
            onChange={(event) => change({ effort: event.target.value || null })}
          >
            <option value="">Default</option>
            {efforts.map((one) => (
              <option key={one} value={one}>
                {one}
              </option>
            ))}
          </select>
        </label>
      )}
      <AskedOf
        asking={models}
        doing={`Asking ${startWith.name} for its models…`}
        failed="Couldn't read its models"
        isDisabled={isDisabled}
        onAskAgain={onAskAgain}
      />
    </>
  );
}

function ExistingSession(props: RemoteFieldsProps) {
  const { startWith, choice, isDisabled, labelOf, onAgent, onAskAgain } = props;
  const { name } = startWith;
  const { sessions, readAt, session, search, listing, change } = choice;
  const isRead = listing.read.status === "ready";
  const onSearchKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
    // Enter chooses, and doesn't start the agent as it does in the form's other fields.
    event.preventDefault();
    const first = sessions.find(({ heldBy }) => heldBy === null);
    if (first !== undefined) change({ session: first });
  };
  return (
    <div className="start-agent-field">
      <div
        className="start-agent-choices start-agent-sessions"
        onKeyDown={(event) => stepRows(event, "li > button")}
      >
        <input
          type="search"
          aria-label={`Search sessions on ${name}`}
          placeholder={`Search sessions on ${name}`}
          value={search}
          readOnly={isDisabled}
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          onChange={(event) => change({ search: event.target.value })}
          onKeyDown={onSearchKeyDown}
        />
        {sessions.length > 0 && (
          <ul>
            {sessions.map((one) => (
              <SessionRow
                key={one.id}
                session={one}
                now={readAt}
                isPicked={one.id === session?.id}
                isDisabled={isDisabled}
                labelOf={labelOf}
                onPress={() =>
                  one.heldBy === null ? change({ session: one }) : onAgent(one.heldBy)
                }
              />
            ))}
          </ul>
        )}
        {isRead && sessions.length === 0 && (
          <p>{search.trim() === "" ? "There is no session there yet." : "No session matches."}</p>
        )}
      </div>
      <AskedOf
        asking={listing}
        doing={`Looking on ${name}…`}
        failed={`Couldn't look on ${name}`}
        isDisabled={isDisabled}
        onAskAgain={onAskAgain}
      />
      <p className="start-agent-hint">
        {session === null
          ? "The agent goes on in the session you pick, not in a copy, on that session's model."
          : `Goes on in ${titleOf(session)}: the same session, not a copy, on its own model.`}
      </p>
    </div>
  );
}

const titleOf = ({ title }: RemoteSession) => title || "untitled";

interface SessionRowProps {
  readonly session: RemoteSession;
  readonly now: number;
  readonly isPicked: boolean;
  readonly isDisabled: boolean;
  readonly labelOf: (id: string) => string | null;
  readonly onPress: () => void;
}

/** A session there. One that an agent is on leads to that agent. */
function SessionRow({ session, now, isPicked, isDisabled, labelOf, onPress }: SessionRowProps) {
  const { folder, heldBy, working, updatedAt } = session;
  const state =
    heldBy === null
      ? working
        ? "working"
        : "idle"
      : `open as ${labelOf(heldBy) ?? "an agent of yours"}`;
  return (
    <li>
      <button
        type="button"
        className="picks"
        aria-current={isPicked ? "true" : undefined}
        disabled={isDisabled}
        onClick={onPress}
      >
        <span className="start-agent-choice">{titleOf(session)}</span>{" "}
        <span className="start-agent-choice-note">{since(updatedAt, now)}</span>{" "}
        <span className="start-agent-choice-note start-agent-session-where">
          {folder} · {state}
        </span>
      </button>
    </li>
  );
}
