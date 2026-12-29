import { Button } from "@bazhen/web-ui/Button.tsx";
import { ConfirmDialog } from "@bazhen/web-ui/ConfirmDialog.tsx";
import { Dialog } from "@bazhen/web-ui/Dialog.tsx";
import type { DesktopAnswer, DesktopComputer } from "../../host/desktop-bridge.ts";
import { type SubmitEvent, useCallback, useEffect, useId, useRef, useState } from "react";
import type { AppComputers } from "../../host/app-computers.ts";
import { useComputerActions } from "../../subjects/computers.ts";
import { Said } from "../start-agent/fields.tsx";
import { notDone } from "./computer-words.ts";
import "./edit-project.css";

/** The longest name a computer has. */
const NAME_MAX = 64;
const NO_ANSWER = "The app didn't answer. Try again.";
const CONNECTING = "Connecting…";
/** What a field takes as it is typed: names of computers, which no spelling or capital helps. */
const AS_TYPED = { autoCapitalize: "off", autoCorrect: "off", spellCheck: false } as const;

interface ComputerDialogProps {
  readonly app: AppComputers;
  readonly isOpen: boolean;
  readonly onClose: () => void;
}

/** One ask of the app's at a time, which can take as long as ssh does, and why it changed nothing. */
function useAsk({ app, onClose }: Pick<ComputerDialogProps, "app" | "onClose">) {
  const [isPending, setPending] = useState(false);
  const [why, setWhy] = useState<string | null>(null);
  /** Whether the app is to give up what was asked once this window is left. */
  const isAwaited = useRef(false);
  const giveUp = useCallback(() => {
    if (isAwaited.current) void app.giveUp();
    isAwaited.current = false;
  }, [app]);
  // Settings may be left under it, as by a click on a notification.
  useEffect(() => giveUp, [giveUp]);
  const ask = (post: () => Promise<DesktopAnswer>, onUnnamed?: (name: string) => void) => {
    if (isPending) return;
    setPending(true);
    isAwaited.current = true;
    setWhy(null);
    const hear = (answer: DesktopAnswer) => {
      setPending(false);
      isAwaited.current = false;
      if (answer.kind === "done") onClose();
      if (answer.kind === "refused") setWhy(answer.why);
      if (answer.kind === "unnamed") onUnnamed?.(answer.name);
    };
    post().then(hear, () => hear({ kind: "refused", why: NO_ANSWER }));
  };
  return {
    isPending,
    why,
    ask,
    typeIn: () => setWhy(null),
    /** Closes it, giving up what has no answer yet. */
    leave: () => {
      giveUp();
      onClose();
    },
  };
}

/** The window that adds another computer to the desktop app, by what the person types after ssh. */
export function AddComputer({ app, isOpen, onClose }: ComputerDialogProps) {
  const id = useId();
  const [destination, setDestination] = useState("");
  /** The name asked for, where the computer that answered has none; null until one did. */
  const [name, setName] = useState<string | null>(null);
  const { isPending, why, ask, typeIn, leave } = useAsk({ app, onClose });
  const destinationInput = useRef<HTMLInputElement>(null);
  const nameInput = useRef<HTMLInputElement>(null);
  const isNamed = name !== null;
  useEffect(() => {
    if (why !== null) destinationInput.current?.focus();
  }, [why]);
  useEffect(() => {
    if (isNamed) nameInput.current?.focus();
  }, [isNamed]);
  const canAdd = destination.trim() !== "" && name?.trim() !== "";
  const submit = (event: SubmitEvent) => {
    event.preventDefault();
    if (!canAdd) return;
    ask(async () => {
      const answer = await app.add(destination.trim(), name);
      // It may be another computer that is tried next, with a name of its own.
      if (answer.kind === "refused") setName(null);
      return answer;
    }, setName);
  };
  return (
    <Dialog
      title="Add a computer"
      isOpen={isOpen}
      onOpenChange={(open) => !open && leave()}
      headAction={<Button onPress={leave}>Cancel</Button>}
      actions={
        <Button
          type="submit"
          form={`${id}-form`}
          variant="attention"
          isPending={isPending}
          isDisabled={!canAdd}
        >
          Add computer
        </Button>
      }
    >
      <form id={`${id}-form`} className="start-agent" onSubmit={submit}>
        <label className="start-agent-field">
          <span className="start-agent-label">What you type after ssh</span>
          <input
            ref={destinationInput}
            {...AS_TYPED}
            autoFocus
            className="start-agent-path"
            placeholder="my-dev-box"
            value={destination}
            readOnly={isPending || isNamed}
            aria-invalid={why !== null}
            aria-describedby={`${id}-destination`}
            onChange={(event) => {
              typeIn();
              setDestination(event.target.value);
            }}
          />
        </label>
        <Said
          id={`${id}-destination`}
          why={why}
          hint={
            isPending
              ? CONNECTING
              : "Bazhen must be installed there. The app gets in by your own ssh login, so you need no pairing code."
          }
        />
        {isNamed && (
          <>
            <label className="start-agent-field start-agent-group">
              <span className="start-agent-label">Name</span>
              <input
                ref={nameInput}
                {...AS_TYPED}
                maxLength={NAME_MAX}
                value={name}
                readOnly={isPending}
                aria-describedby={`${id}-name`}
                onChange={(event) => setName(event.target.value)}
              />
            </label>
            <Said
              id={`${id}-name`}
              why={null}
              hint="It has no name of its own yet. This one is for this app."
            />
          </>
        )}
      </form>
    </Dialog>
  );
}

interface EditComputerProps extends ComputerDialogProps {
  /** As it was when the window opened. */
  readonly computer: DesktopComputer;
  /** Whether the person turned messages between the agents there and here on. */
  readonly hasMessages: boolean;
  /** Once the app has it so, by the name and the ssh that were typed. */
  readonly onEdited: (name: string, destination: string) => void;
  /** Once it is removed, instead of `onClose`. */
  readonly onRemoved: () => void;
}

/** The window that changes what the desktop app calls a computer and how it gets there, or removes it. */
export function EditComputer(props: EditComputerProps) {
  const { app, computer, hasMessages, isOpen, onClose, onEdited, onRemoved } = props;
  const id = useId();
  const [name, setName] = useState(computer.name);
  const [destination, setDestination] = useState(computer.destination);
  const { isPending, why, ask, typeIn, leave } = useAsk({ app, onClose });
  const destinationInput = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (why !== null) destinationInput.current?.focus();
  }, [why]);
  const submit = (event: SubmitEvent) => {
    event.preventDefault();
    const typed = destination.trim();
    if (typed === "") return;
    ask(async () => {
      const answer = await app.edit(computer.id, name, typed);
      if (answer.kind === "done") onEdited(name.trim(), typed);
      return answer;
    });
  };
  return (
    <Dialog
      title={`Edit ${computer.name}`}
      isOpen={isOpen}
      onOpenChange={(open) => !open && leave()}
      headAction={<Button onPress={leave}>Cancel</Button>}
      actions={
        <>
          <span className="edit-project-forget">
            <ConfirmDialog
              trigger={
                <Button variant="quiet" isDisabled={isPending}>
                  Remove computer…
                </Button>
              }
              title={`Remove ${computer.name}?`}
              message={
                <>
                  <p>
                    <code>ssh {computer.destination}</code>
                  </p>
                  <p>
                    This app forgets it, with the settings and the unsent comments of its page here.
                    Bazhen and its agents there go on.
                    {hasMessages && " Messages between the agents there and here end too."}
                  </p>
                </>
              }
              confirm="Remove computer"
              destructive
              isDisabled={isPending}
              onConfirm={() => {
                void app.remove(computer.id);
                onRemoved();
              }}
            />
          </span>
          <Button
            type="submit"
            form={`${id}-form`}
            variant="primary"
            isPending={isPending}
            isDisabled={destination.trim() === ""}
          >
            Save
          </Button>
        </>
      }
    >
      <form id={`${id}-form`} className="start-agent" onSubmit={submit}>
        <label className="start-agent-field">
          <span className="start-agent-label">Name</span>
          <input
            {...AS_TYPED}
            maxLength={NAME_MAX}
            value={name}
            readOnly={isPending}
            aria-describedby={`${id}-name`}
            onChange={(event) => setName(event.target.value)}
          />
        </label>
        <Said
          id={`${id}-name`}
          why={null}
          hint="For this app only. The computer's own name, which its page and messages go by, is set in its own Settings, under Computers. Leave this empty to go by that one again from the next connection on."
        />
        <label className="start-agent-field start-agent-group">
          <span className="start-agent-label">What you type after ssh</span>
          <input
            ref={destinationInput}
            {...AS_TYPED}
            className="start-agent-path"
            value={destination}
            readOnly={isPending}
            aria-invalid={why !== null}
            aria-describedby={`${id}-destination`}
            onChange={(event) => {
              typeIn();
              setDestination(event.target.value);
            }}
          />
        </label>
        <Said
          id={`${id}-destination`}
          why={why}
          hint={isPending ? CONNECTING : "Changed only once the same Bazhen answers there."}
        />
      </form>
    </Dialog>
  );
}

interface NameComputerProps extends Omit<ComputerDialogProps, "app"> {
  /** What the person called this computer as the window opened, or null. */
  readonly name: string | null;
  /** What it goes by without a name. */
  readonly host: string;
}

/** The window that names the computer whose Settings this is. */
export function NameComputer({ name: was, host, isOpen, onClose }: NameComputerProps) {
  const id = useId();
  const [name, setName] = useState(was ?? "");
  const [isPending, setPending] = useState(false);
  const [why, setWhy] = useState<string | null>(null);
  const nameInput = useRef<HTMLInputElement>(null);
  const actions = useComputerActions();
  useEffect(() => {
    if (why !== null) nameInput.current?.focus();
  }, [why]);
  const submit = (event: SubmitEvent) => {
    event.preventDefault();
    if (isPending) return;
    setPending(true);
    setWhy(null);
    const typed = name.trim();
    actions.name(typed === "" ? null : typed).then(onClose, (error: unknown) => {
      setPending(false);
      setWhy(notDone(error));
    });
  };
  return (
    <Dialog
      title="Edit this computer"
      isOpen={isOpen}
      onOpenChange={(open) => !open && onClose()}
      headAction={<Button onPress={onClose}>Cancel</Button>}
      actions={
        <Button type="submit" form={`${id}-form`} variant="primary" isPending={isPending}>
          Save
        </Button>
      }
    >
      <form id={`${id}-form`} className="start-agent" onSubmit={submit}>
        <label className="start-agent-field">
          <span className="start-agent-label">Name</span>
          <input
            ref={nameInput}
            {...AS_TYPED}
            autoFocus
            maxLength={NAME_MAX}
            placeholder={host}
            value={name}
            readOnly={isPending}
            aria-invalid={why !== null}
            aria-describedby={`${id}-name`}
            onChange={(event) => {
              setWhy(null);
              setName(event.target.value);
            }}
          />
        </label>
        <Said
          id={`${id}-name`}
          why={why}
          hint="Your other computers see this name. Leave it empty to use the host name."
        />
      </form>
    </Dialog>
  );
}
