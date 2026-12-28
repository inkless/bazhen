import { Button } from "@bazhen/web-ui/Button.tsx";
import { type ReactNode, type SubmitEvent, useEffect, useId, useRef, useState } from "react";
import "./rename.css";

/** What a check makes of what was typed: the name to ask for, or why it can't be one. */
export type Checked<Name> = { name: Name } | { problem: string };

export type RenameProps<Name> = {
  /** The name the field starts with, empty for something that has none. */
  name: string;
  /** What the form is called, as "Rename the agent". */
  label: string;
  /** What its button says, where that isn't Rename. */
  verb?: string;
  /** What the field is called, where that isn't Name. */
  field?: string;
  /** Shown in the field while it is empty. */
  placeholder?: string;
  /** The field has a line of its own, for what is longer than a name. */
  isLong?: boolean;
  /** The name as it is drawn beside the button. */
  children: ReactNode;
  /** A button after Rename. */
  beside?: ReactNode;
  /** Reads what was typed, its outer spaces gone. */
  check: (typed: string) => Checked<Name>;
  /** Said under the field while renaming. */
  note?: ReactNode;
  /**
   * Asks for the name, already checked. It gives null once renamed, or why this name is refused,
   * which is said beside the field; the caller says any other failure itself, and rejects.
   */
  onRename: (name: Name) => Promise<string | null>;
};

/** A name and its Rename, which opens a field in the name's place. */
export function Rename<Name>(props: RenameProps<Name>) {
  const [renaming, setRenaming] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const refocus = useRef(false);
  useEffect(() => {
    if (renaming || !refocus.current) return;
    refocus.current = false;
    button.current?.focus();
  }, [renaming]);
  if (renaming) {
    const done = () => {
      refocus.current = true;
      setRenaming(false);
    };
    return <RenameForm {...props} onDone={done} />;
  }
  return (
    <div className="rename">
      {props.children}
      <Button ref={button} size="sm" onPress={() => setRenaming(true)}>
        {props.verb ?? "Rename"}
      </Button>
      {props.beside}
    </div>
  );
}

/** The field a name is changed in, focused as it opens. `onDone` closes it, renamed or not. */
export function RenameForm<Name>({
  name: current,
  label,
  field: fieldName = "Name",
  placeholder,
  isLong = false,
  check,
  note,
  onRename,
  onDone,
}: Omit<RenameProps<Name>, "children"> & { onDone: () => void }) {
  const [typed, setTyped] = useState(current);
  const [problem, setProblem] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const field = useRef<HTMLInputElement>(null);
  const id = useId();
  useEffect(() => field.current?.focus(), []);

  const save = (event: SubmitEvent) => {
    event.preventDefault();
    if (pending) return;
    if (typed.trim() === current) {
      onDone();
      return;
    }
    const checked = check(typed.trim());
    if ("problem" in checked) {
      setProblem(checked.problem);
      return;
    }
    setPending(true);
    onRename(checked.name).then(
      (refused) => {
        setPending(false);
        if (refused === null) onDone();
        else setProblem(refused);
      },
      () => setPending(false),
    );
  };

  return (
    <form className={isLong ? "rename rename-long" : "rename"} aria-label={label} onSubmit={save}>
      <input
        ref={field}
        aria-label={fieldName}
        placeholder={placeholder}
        value={typed}
        aria-invalid={problem !== null}
        aria-describedby={problem === null ? undefined : id}
        autoCapitalize="off"
        autoCorrect="off"
        spellCheck={false}
        onChange={(event) => {
          setTyped(event.target.value);
          setProblem(null);
        }}
        onKeyDown={(event) => {
          // An Escape while composing is the input method's own.
          if (event.key !== "Escape" || event.nativeEvent.isComposing) return;
          // Kept from a sheet or dialog around it, which would close too.
          event.stopPropagation();
          if (!pending) onDone();
        }}
      />
      <Button type="submit" size="sm" variant="primary" isPending={pending}>
        Save
      </Button>
      <Button size="sm" isDisabled={pending} onPress={onDone}>
        Cancel
      </Button>
      {problem !== null && (
        <p id={id} className="rename-problem" role="alert">
          {problem}
        </p>
      )}
      {note !== undefined && <p className="rename-note">{note}</p>}
    </form>
  );
}
