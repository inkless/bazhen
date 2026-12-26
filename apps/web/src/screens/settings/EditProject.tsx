import { Button } from "@bazhen/web-ui/Button.tsx";
import { ConfirmDialog } from "@bazhen/web-ui/ConfirmDialog.tsx";
import { Dialog } from "@bazhen/web-ui/Dialog.tsx";
import { type SubmitEvent, useEffect, useId, useRef, useState } from "react";
import { mayBeDone } from "../../subjects/launch.ts";
import {
  fromHome,
  type ListedProject,
  type ProjectChanges,
  useProjectActions,
} from "../../subjects/projects.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import { lettersProblem } from "../new-project/checks.ts";
import "../new-project/new-project.css";
import { WorktreesSwitch } from "../new-project/WorktreesSwitch.tsx";
import { useKeyOf } from "../request-key.ts";
import { Problem } from "../start-agent/fields.tsx";
import "./edit-project.css";

export interface EditProjectProps {
  /** As it was when the window opened, which is what its changes are told from. */
  readonly project: ListedProject;
  /** The daemon's home folder, drawn as `~`. */
  readonly home: string | null;
  readonly isOpen: boolean;
  readonly onClose: () => void;
  /** Once it is off the list, instead of `onClose`. */
  readonly onForgotten: () => void;
}

type Field = "folder" | "prefix";
/** As the window has them, from the top. */
const FIELDS: readonly Field[] = ["folder", "prefix"];

/** The first field an answer found wrong: a new one for each answer, so each takes focus there. */
interface ToFix {
  readonly field: Field | undefined;
}

interface Refused {
  /** What is wrong with each field, until it is typed in. */
  readonly fields: Partial<Record<Field, string>>;
  /** What is about no field. */
  readonly why: string | null;
}

/** What the daemon says of a field, which has no capital or full stop, as a sentence. */
const sentence = (said: string) =>
  `${said.charAt(0).toUpperCase()}${said.slice(1)}${said.endsWith(".") ? "" : "."}`;

function readRefusal(error: unknown): Refused {
  const said = refusalOf(error).fields;
  const of = (field: Field) => {
    const message = said.find((one) => one.field === field)?.message;
    return message === undefined ? {} : { [field]: sentence(message) };
  };
  const fields = { ...of("folder"), ...of("prefix") };
  return { fields, why: Object.keys(fields).length === 0 ? failureOf(error) : null };
}

/** Sends one request of the window's at a time. */
function useSend() {
  const actions = useProjectActions();
  const keys = useKeyOf(() => actions.newKey());
  const [pending, setPending] = useState<"change" | "forget" | null>(null);
  const [refused, setRefused] = useState<Refused | null>(null);
  const [toFix, setToFix] = useState<ToFix | null>(null);
  /** Changes asked for with no answer, which may have been made. */
  const [unanswered, setUnanswered] = useState<ProjectChanges>({});
  const send = (
    what: "change" | "forget",
    post: () => Promise<void>,
    done: () => void,
    changes: ProjectChanges = {},
  ) => {
    if (pending !== null) return;
    setPending(what);
    setRefused(null);
    post().then(done, (error: unknown) => {
      if (!mayBeDone(error)) keys.settle();
      else setUnanswered((before) => ({ ...before, ...changes }));
      const read = readRefusal(error);
      setRefused(read);
      setToFix({ field: FIELDS.find((field) => read.fields[field] !== undefined) });
      setPending(null);
    });
  };
  return {
    pending,
    refused,
    toFix,
    unanswered,
    change: (id: string, changes: ProjectChanges, done: () => void) =>
      send("change", () => actions.change(id, changes, keys.keyOf(changes)), done, changes),
    forget: (id: string, done: () => void) =>
      send("forget", () => actions.forget(id, keys.keyOf({ forget: id })), done),
    typeIn: (field: Field) =>
      setRefused((now) => now && { why: null, fields: { ...now.fields, [field]: undefined } }),
  };
}

/** The window that changes a project's folder, letters and worktrees, all at once or not at all. */
export function EditProject({ project, home, isOpen, onClose, onForgotten }: EditProjectProps) {
  const id = useId();
  const before = {
    folder: fromHome(project.folder, home),
    prefix: project.prefix ?? "",
    worktrees: project.worktrees,
  };
  const [folder, setFolder] = useState(before.folder);
  const [letters, setLetters] = useState(before.prefix);
  const [worktrees, setWorktrees] = useState(before.worktrees);
  const [hasLeftLetters, setLeftLetters] = useState(false);
  const { pending, refused, toFix, unanswered, change, forget, typeIn } = useSend();
  const isBusy = pending !== null;

  const folderInput = useRef<HTMLInputElement>(null);
  const lettersInput = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (toFix?.field === "folder") folderInput.current?.focus();
    if (toFix?.field === "prefix") lettersInput.current?.focus();
  }, [toFix]);

  const mistake = hasLeftLetters && letters !== before.prefix ? lettersProblem(letters) : null;
  const why = {
    folder: refused?.fields.folder ?? null,
    prefix: refused?.fields.prefix ?? mistake,
  };
  const submit = (event: SubmitEvent) => {
    event.preventDefault();
    const typed = folder.trim();
    if (typed === "") return;
    // What was asked for with no answer may stand, so it is sent again even if put back since.
    const changes: ProjectChanges = {
      ...(("folder" in unanswered || typed !== before.folder) && { folder: typed }),
      ...(("prefix" in unanswered || letters !== before.prefix) && { prefix: letters }),
      ...(("worktrees" in unanswered || worktrees !== before.worktrees) && { worktrees }),
    };
    if (Object.keys(changes).length === 0) onClose();
    else change(project.id, changes, onClose);
  };
  const field = (one: Field) => ({
    readOnly: isBusy,
    "aria-invalid": why[one] !== null,
    "aria-describedby": `${id}-${one}`,
    autoCorrect: "off",
    spellCheck: false,
  });
  return (
    <Dialog
      title={`Edit ${project.name}`}
      isOpen={isOpen}
      onOpenChange={(open) => !open && onClose()}
      isDismissable={!isBusy}
      headAction={
        <Button isDisabled={isBusy} onPress={onClose}>
          Cancel
        </Button>
      }
      actions={
        <>
          <span className="edit-project-forget">
            <ConfirmDialog
              trigger={
                <Button variant="quiet" isDisabled={isBusy} isPending={pending === "forget"}>
                  Forget project…
                </Button>
              }
              title={`Forget ${project.name}?`}
              message={
                <>
                  <p>
                    Its agents and tasks go under No project, and nothing else about them changes.
                    Its folder and what is in it stay as they are.
                  </p>
                  <p>If you make a project with this name again, they come back to it.</p>
                </>
              }
              confirm="Forget project"
              destructive
              isDisabled={isBusy}
              onConfirm={() => forget(project.id, onForgotten)}
            />
          </span>
          <Button
            type="submit"
            form={`${id}-form`}
            variant="primary"
            isPending={pending === "change"}
            isDisabled={folder.trim() === "" || pending === "forget"}
          >
            Save
          </Button>
        </>
      }
    >
      <form id={`${id}-form`} className="start-agent" onSubmit={submit}>
        <label className="start-agent-field">
          <span className="start-agent-label">Folder</span>
          <input
            ref={folderInput}
            {...field("folder")}
            className="start-agent-path"
            autoCapitalize="off"
            value={folder}
            onChange={(event) => {
              typeIn("folder");
              setFolder(event.target.value);
            }}
          />
        </label>
        <Said id={`${id}-folder`} why={why.folder} hint="New agents start here." />
        <label className="start-agent-field start-agent-group">
          <span className="start-agent-label">Letters for short IDs</span>
          <input
            ref={lettersInput}
            {...field("prefix")}
            className="new-project-letters"
            autoCapitalize="characters"
            value={letters}
            onChange={(event) => {
              typeIn("prefix");
              setLeftLetters(false);
              setLetters(event.target.value.toUpperCase());
            }}
            onBlur={() => setLeftLetters(true)}
          />
        </label>
        <Said
          id={`${id}-prefix`}
          why={why.prefix}
          hint="Used for new tasks. Tasks already there keep their IDs."
        />
        <WorktreesSwitch isSelected={worktrees} isDisabled={isBusy} onChange={setWorktrees} />
        <Problem id={`${id}-save`} why={refused?.why ?? null} />
      </form>
    </Dialog>
  );
}

/** What is wrong with the field above, or else what it is for. */
const Said = ({ id, why, hint }: { id: string; why: string | null; hint: string }) =>
  why === null ? (
    <p id={id} className="start-agent-hint">
      {hint}
    </p>
  ) : (
    <Problem id={id} why={why} />
  );
