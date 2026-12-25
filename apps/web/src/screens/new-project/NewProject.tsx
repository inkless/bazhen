import { Button } from "@bazhen/web-ui/Button.tsx";
import { Dialog } from "@bazhen/web-ui/Dialog.tsx";
import { type SubmitEvent, useEffect, useId, useRef, useState } from "react";
import { type Project, useProjects } from "../../shell/project.tsx";
import type { Making } from "../../shell/Shell.tsx";
import { mayBeDone } from "../../subjects/launch.ts";
import {
  type NewProject as Asked,
  useProjectActions,
  useSuggestedLetters,
} from "../../subjects/projects.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import { useKeyOf } from "../request-key.ts";
import { LastUsed, Problem } from "../start-agent/fields.tsx";
import { checkProjectName, lettersProblem } from "./checks.ts";
import "./new-project.css";

/** The form that makes a project. Each opening starts afresh, from `start` or empty. */
export function NewProject({ isOpen, ...making }: Making) {
  const [opening, setOpening] = useState({ isOpen, count: 0 });
  if (opening.isOpen !== isOpen) {
    setOpening({ isOpen, count: opening.count + (isOpen ? 1 : 0) });
  }
  return <NewProjectForm key={opening.count} isOpen={isOpen} {...making} />;
}

/** Why a save was refused. */
interface Refused {
  readonly asked: Asked;
  readonly why: string;
  readonly code: unknown;
  /** Whether the project may be saved all the same. */
  readonly isUnsure: boolean;
}

/** Saves one project at a time, and hands it to `onMade`. */
function useSave(onMade: Making["onMade"]) {
  const actions = useProjectActions();
  const [pending, setPending] = useState(false);
  const [refused, setRefused] = useState<Refused | null>(null);
  /** The last save, if whether it was done isn't known. */
  const [unanswered, setUnanswered] = useState<Asked | null>(null);
  const saves = useKeyOf(() => actions.newKey());
  const save = (asked: Asked) => {
    if (pending) return;
    setPending(true);
    setRefused(null);
    actions.save(asked, saves.keyOf(asked)).then(onMade, (error: unknown) => {
      const isUnsure = mayBeDone(error);
      setUnanswered(isUnsure ? asked : null);
      if (!isUnsure) saves.settle();
      setRefused({ asked, why: failureOf(error), code: refusalOf(error).code, isUnsure });
      setPending(false);
    });
  };
  return { save, pending, refused, unanswered, forgetRefusal: () => setRefused(null) };
}

type Field = "name" | "folder" | "letters";

function NewProjectForm({ isOpen, onOpenChange, start, onMade }: Making) {
  const id = useId();
  const { projects } = useProjects();
  const [name, setName] = useState(start?.name ?? "");
  const [folder, setFolder] = useState(start?.folder ?? "");
  /** The letters the person typed; null while they follow the name. */
  const [typed, setTyped] = useState<string | null>(null);
  /** The fields whose own mistakes are said: those left, and not typed in since. */
  const [left, setLeft] = useState<ReadonlySet<Field>>(new Set());
  const { save, pending, refused, unanswered, forgetRefusal } = useSave(onMade);
  /** The name of a save not answered, which may be why the list has it. */
  const [unsure, setUnsure] = useState<string | null>(null);
  if (refused?.isUnsure && refused.asked.name !== unsure) setUnsure(refused.asked.name);

  const suggested = useSuggestedLetters(isOpen ? name.trim() : "");
  const letters = typed ?? suggested.letters;
  /** Emptied, they follow the name again. */
  const own = typed === "" ? null : typed;
  /** The name it opened with is in the list, for its agents, until it is saved. */
  const isOwn = (project: Project) => project.savedId === undefined && project.name === start?.name;
  const others = projects.filter((project) => project.name !== unsure && !isOwn(project));
  const checked = checkProjectName(name, others);
  const problems = {
    name: "problem" in checked ? checked.problem : null,
    letters: own === null ? null : lettersProblem(own),
  };
  /** A name taken and letters taken are refused alike, and only the first is in the list. */
  const refusedFor = (): Field | null => {
    if (refused?.code === "invalid_request") return "folder";
    if (refused?.code !== "conflict") return null;
    const listed = projects.filter((project) => !isOwn(project));
    const isListed = "problem" in checkProjectName(refused.asked.name, listed);
    return isListed || refused.asked.prefix === undefined ? "name" : "letters";
  };
  const about = refusedFor();
  const whyOf = (field: Field) => {
    if (refused !== null && about === field) return refused.why;
    return field !== "folder" && left.has(field) && !pending ? problems[field] : null;
  };
  const why = { name: whyOf("name"), folder: whyOf("folder"), letters: whyOf("letters") };

  const nameInput = useRef<HTMLInputElement>(null);
  const folderInput = useRef<HTMLInputElement>(null);
  const lettersInput = useRef<HTMLInputElement>(null);
  const { askAgain } = suggested;
  useEffect(() => {
    if (refused === null) return;
    if (about === "name") nameInput.current?.focus();
    if (about === "folder") folderInput.current?.focus();
    if (about === "letters") {
      lettersInput.current?.focus();
      askAgain();
    }
  }, [about, refused, askAgain]);

  const leave = (field: Field) => setLeft((before) => new Set(before).add(field));
  const typeIn = (field: Field) => {
    forgetRefusal();
    setLeft((before) => new Set([...before].filter((one) => one !== field)));
  };
  const canSave = name.trim() !== "" && folder.trim() !== "";
  const submit = (event: SubmitEvent) => {
    event.preventDefault();
    if (!canSave) return;
    if ("problem" in checked || problems.letters !== null) {
      setLeft(new Set(["name", "letters"]));
      (problems.name === null ? lettersInput : nameInput).current?.focus();
      return;
    }
    const asked = { name: checked.name, folder: folder.trim() };
    const isSame = unanswered?.name === asked.name && unanswered.folder === asked.folder;
    // Its letters may have been suggested since, which would make it another request.
    const before = isSame ? unanswered.prefix : undefined;
    const prefix = own ?? before ?? (suggested.isOfName && !isSame ? suggested.letters : undefined);
    save({ ...asked, ...(prefix !== undefined && { prefix }) });
  };

  const field = (one: Field) => ({
    readOnly: pending,
    "aria-invalid": why[one] !== null,
    "aria-describedby": why[one] === null ? undefined : `${id}-${one}`,
    autoCorrect: "off",
    spellCheck: false,
  });
  const isTaken = about === "letters" && refused?.asked.prefix === letters;
  const isShort = letters !== "" && lettersProblem(letters) === null && !isTaken;
  return (
    <Dialog
      title="New project"
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      isDismissable={!pending}
      headAction={
        <Button isDisabled={pending} onPress={() => onOpenChange(false)}>
          Cancel
        </Button>
      }
      actions={
        <Button
          type="submit"
          form={`${id}-form`}
          variant="attention"
          isPending={pending}
          isDisabled={!canSave}
        >
          Create project
        </Button>
      }
    >
      <form id={`${id}-form`} className="start-agent" onSubmit={submit}>
        <label className="start-agent-field">
          <span className="start-agent-label">Name</span>
          <input
            ref={nameInput}
            {...field("name")}
            autoFocus
            autoCapitalize="off"
            value={name}
            onChange={(event) => {
              typeIn("name");
              setName(event.target.value);
            }}
            onBlur={() => name !== "" && leave("name")}
          />
        </label>
        <Problem id={`${id}-name`} why={why.name} />
        <label className="start-agent-field start-agent-group">
          <span className="start-agent-label">Folder</span>
          <input
            ref={folderInput}
            {...field("folder")}
            className="start-agent-path"
            autoCapitalize="off"
            placeholder="~/src/…"
            value={folder}
            onChange={(event) => {
              typeIn("folder");
              setFolder(event.target.value);
            }}
          />
        </label>
        <Problem id={`${id}-folder`} why={why.folder} />
        <LastUsed
          isDisabled={pending}
          onPick={(picked) => {
            typeIn("folder");
            setFolder(picked);
          }}
        />
        <label className="start-agent-field start-agent-group">
          <span className="start-agent-label">Letters for short IDs</span>
          <input
            ref={lettersInput}
            {...field("letters")}
            className="new-project-letters"
            autoCapitalize="characters"
            value={letters}
            onChange={(event) => {
              typeIn("letters");
              setTyped(event.target.value.toUpperCase());
            }}
            onBlur={() => {
              if (typed === "") setTyped(null);
              else leave("letters");
            }}
          />
        </label>
        <Problem id={`${id}-letters`} why={why.letters} />
        <p className="start-agent-hint">
          {isShort
            ? `Its tasks will be ${letters}-1, ${letters}-2 and so on.`
            : "Bazhen suggests them from the name."}
        </p>
        <Problem id={`${id}-save`} why={refused !== null && about === null ? refused.why : null} />
      </form>
    </Dialog>
  );
}
