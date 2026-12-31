import { Meter } from "@bazhen/web-ui/Meter.tsx";
import type {
  AgentState,
  AgentToldResponse,
  HarnessId,
  ListedLauncher,
  RemoteWork,
} from "@bazhen/protocol/web";
import type { ReactNode } from "react";
import { RouteLink } from "../../shell/router.tsx";
import { taskRoute } from "../../shell/routes.ts";
import { AgentLabel } from "../../subjects/agent-name.tsx";
import type { Answer } from "../../subjects/start-texts.ts";
import { AttachCommand } from "../attach/AttachCommand.tsx";
import { RemoteTag } from "../../subjects/RemoteTag.tsx";
import { contextTone, since } from "../fleet/line.ts";
import { harnessName, presetName } from "./agent.ts";
import { type ContextUse, contextSaid, noPercentSaid } from "./context.ts";
import { ConnectLauncher } from "./ConnectLauncher.tsx";
import { NotesFolder, type NotesFolderProps } from "./NotesFolder.tsx";
import { type PinProps, RenameAgent, type RenameAgentProps } from "./RenameAgent.tsx";
import "../tasks/task-page.css";

export type AgentFactsProps = {
  agent: {
    id: string;
    /** What it was named; empty for one with no name. */
    name: string;
    /** What a screen calls it. */
    label: string;
    /** Not known before the fleet is read. */
    pinned: boolean | undefined;
    state: AgentState;
    harness: HarnessId;
    /** The launcher in `config.toml` it was started through; null for none. */
    launcher: string | null;
    /** Null until its harness reports one. */
    model: string | null;
    /** How hard that model thinks, in its harness's word; null while that isn't known. */
    effort: string | null;
    /** The key of the preset it was started from; null for none. */
    preset: string | null;
    /** The text it was given at its launch. */
    told: Answer<AgentToldResponse>;
    /** The agent that launched it, or null when the person did. */
    startedBy: { id: string; label: string } | null;
    /** The tasks it holds besides the one shown over these. */
    tasks: readonly { taskId: string; shortId: string | null; title: string }[];
    /** The project it is in; null for none. */
    project: string | null;
    /** The folder of its own notes; null while that isn't known. */
    notes: Pick<NotesFolderProps, "folder" | "presetFolder" | "isEmpty"> | null;
    /** What it waits on a person for, where its harness says so in words. */
    waitsOn: string | null;
    /** Null until its harness reports how full it is. */
    context: ContextUse | null;
    /** The tokens its context was last said to hold, a percent told or not; null for none said. */
    tokensHeld: number | null;
    lastStartedAt: string | null;
    cwd: string;
    /** Where it works, when that isn't this computer. */
    remote: RemoteWork | null;
    /** Why that computer can't be reached; null while it can. */
    away: string | null;
    /** Opens its terminal in the person's own terminal window; null when it can't be attached to. */
    attachCommand: string | null;
  };
  /** Its launcher, as `config.toml` has it now; null for none, or one unread. */
  launcher: ListedLauncher | null;
  /** Has its launcher read again, as one that changed is refused until it is shown again. */
  onReadLauncher: () => void;
  /** The clock how long it has run is counted to. */
  now: number;
  /** Left out for an agent that can't be renamed, as one that has ended. */
  onRename?: RenameAgentProps["onRename"] | undefined;
  /** Left out for an agent whose folder can't be set, as one on another computer. */
  onSetNotes?: NotesFolderProps["onSet"];
  onPin: PinProps["onPin"];
};

function Fact({ name, children }: { name: string; children: ReactNode }) {
  return (
    <>
      <dt>{name}</dt>
      <dd>{children}</dd>
    </>
  );
}

/** How full its context is, and the sizes that is of on a line of their own. */
function ContextFact({ use }: { use: ContextUse }) {
  const { figure, sizes } = contextSaid(use);
  return (
    <Fact name="Context">
      <Meter
        value={use.percent}
        tone={contextTone(use.percent)}
        label="Context used"
        figure={figure}
      />
      {sizes !== null && <div className="agent-context-sizes">{sizes}</div>}
    </Fact>
  );
}

type StartedAsProps = Pick<AgentFactsProps["agent"], "id" | "preset" | "told">;

/** What it was started as, which leads to the text it was given, once that is known to be one. */
function StartedAs({ id, preset, told }: StartedAsProps) {
  const answer = told.status === "ready" ? told.answer : undefined;
  const name = presetName(preset, answer);
  const isNothing = answer?.kind === "nothing" && answer.worktree === undefined;
  if (told.status === "reading" || isNothing) {
    return (
      <>
        {name} {isNothing && <span className="agent-since">Bazhen told it nothing</span>}
      </>
    );
  }
  return (
    <>
      <RouteLink to={{ name: "presets", show: { of: "agent", id } }} className="task-link">
        {name}
      </RouteLink>{" "}
      {answer?.kind === "told" && answer.today === "different" && (
        <span className="agent-since">changed since</span>
      )}
    </>
  );
}

/** What there is to know of an agent, a line each. What it hasn't reported has no line. */
export function AgentFacts(props: AgentFactsProps) {
  const { agent, now, onRename, onSetNotes, onPin, launcher, onReadLauncher } = props;
  const { startedBy, context, lastStartedAt, notes } = agent;
  const effort = agent.effort && `${agent.effort} effort`;
  const harness = [agent.launcher, harnessName(agent.harness), agent.model, effort];
  return (
    <dl className="agent-facts">
      <Fact name="Name">
        {onRename === undefined ? (
          <span className="agent-actions">
            <span className="agent-name-shown">
              <AgentLabel label={agent.label} />
            </span>
            {agent.remote !== null && <RemoteTag />}
          </span>
        ) : (
          <RenameAgent
            name={agent.name}
            called={agent.label}
            isRemote={agent.remote !== null}
            harness={agent.harness}
            onRename={onRename}
            pinned={agent.pinned}
            onPin={onPin}
          />
        )}
      </Fact>
      {agent.away !== null && (
        <Fact name="No connection">
          {agent.away}
          {launcher?.connect !== undefined && (
            <ConnectLauncher
              launcher={launcher}
              after="Connected. The agent joins its session again within seconds."
              onAskAgain={onReadLauncher}
            />
          )}
        </Fact>
      )}
      {agent.waitsOn !== null && <Fact name="Needs you">{agent.waitsOn}</Fact>}
      {agent.tasks.map((task) => (
        <Fact key={task.taskId} name="Task">
          <RouteLink to={taskRoute(task.taskId, task.shortId)} className="task-link">
            {task.shortId !== null && (
              <>
                <span className="agent-task-id">{task.shortId}</span>{" "}
              </>
            )}
            {task.title}
          </RouteLink>
        </Fact>
      ))}
      {agent.project !== null && <Fact name="Project">{agent.project}</Fact>}
      {notes !== null && (notes.folder !== null || onSetNotes !== undefined) && (
        <Fact name="Notes">
          <NotesFolder {...notes} project={agent.project} onSet={onSetNotes} />
        </Fact>
      )}
      <Fact name="Harness">{harness.filter((part) => part !== null).join(" · ")}</Fact>
      <Fact name="Started as">
        <StartedAs id={agent.id} preset={agent.preset} told={agent.told} />
      </Fact>
      <Fact name="Started by">
        {startedBy === null ? (
          "You"
        ) : (
          <RouteLink to={{ name: "agent", id: startedBy.id }} className="task-link">
            <AgentLabel label={startedBy.label} />
          </RouteLink>
        )}
      </Fact>
      {context !== null && <ContextFact use={context} />}
      {context === null && agent.launcher !== null && (
        <Fact name="Context">{noPercentSaid(agent.harness, agent.tokensHeld)}</Fact>
      )}
      {agent.state === "running" && lastStartedAt !== null && (
        <Fact name="Running">{since(lastStartedAt, now)}</Fact>
      )}
      <Fact name="Directory">
        <span className="agent-cwd">{agent.remote?.folder ?? agent.cwd}</span>
        {agent.remote !== null && (
          <>
            {`, on ${agent.launcher ?? "another computer"}`}
            <div className="agent-note">Bazhen sees only this agent&apos;s own session there.</div>
          </>
        )}
      </Fact>
      {agent.attachCommand !== null && (
        <Fact name="Attach">
          <AttachCommand command={agent.attachCommand} />
        </Fact>
      )}
    </dl>
  );
}
