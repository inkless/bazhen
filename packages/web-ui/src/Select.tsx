import {
  type KeyboardEvent,
  type ReactNode,
  type Ref,
  useContext,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { useObjectRef } from "react-aria";
import {
  Autocomplete,
  Input,
  ListBox,
  ListBoxItem,
  type ListBoxItemProps,
  OverlayTriggerStateContext,
  Popover,
  Select as AriaSelect,
  Text,
  TextField,
} from "react-aria-components";
import { Button } from "./Button.tsx";
import { Icon } from "./Icon.tsx";
import { LiveStatus } from "./LiveStatus.tsx";

export interface SelectChoice<Id extends string = string> {
  readonly id: Id;
  readonly label: string;
  /** A small mark after its name, such as a tag; the button shows it too. */
  readonly tag?: ReactNode;
  /** What there is to say of it beside its name. */
  readonly note?: string | null;
  /** Why it can't be chosen. It stays in the list, where the keys and a screen reader reach why. */
  readonly problem?: string | null;
  /** Draws a line over it, between the group it starts and the one before. */
  readonly startsGroup?: boolean;
}

export interface SelectFilter<Choice extends SelectChoice> {
  /** What it narrows, as "Filter projects". */
  readonly label: string;
  /** Those of `choices` that fit what is typed, the best first. */
  readonly find: (choices: readonly Choice[], typed: string) => readonly Choice[];
  /** Said in the list's place where none fits. */
  readonly none: string;
}

export interface SelectProps<Choice extends SelectChoice> {
  /** What is chosen by it, read out before the choice. */
  readonly label: string;
  /** Draws the label over the button, as in a form; else it is only read out. */
  readonly showLabel?: boolean;
  readonly choices: readonly Choice[];
  /** The id of the one chosen; null while there is none. */
  readonly selected: Choice["id"] | null;
  readonly onSelect: (choice: Choice) => void;
  /** What the button says while none is chosen. */
  readonly placeholder?: string;
  /** For a list too long to look through. Whether there is one is settled as the list opens. */
  readonly filter?: SelectFilter<Choice> | undefined;
  /** The id of what is said under it. */
  readonly describedBy?: string | undefined;
  readonly isDisabled?: boolean;
  /** Its button. */
  readonly ref?: Ref<HTMLButtonElement>;
  /** Opens as soon as it is drawn. */
  readonly defaultOpen?: boolean;
}

/**
 * On the closed button letters and the side arrows choose nothing, as React Aria has them do: a key
 * pressed a moment too late would change the choice unseen. Its delegate is what they ask.
 */
const CHOOSES_CLOSED = { keyboardDelegate: {} };

/** A finger's keyboard would cover the list it is there to narrow. */
const isTouch = () => matchMedia("(pointer: coarse)").matches;

const STEPS = new Set(["ArrowDown", "ArrowUp", "Home", "End", "PageDown", "PageUp"]);

const found = (count: number) => (count === 0 ? "" : count === 1 ? "1 result" : `${count} results`);

/**
 * One of a list: a button that says which is chosen, and the list, which floats over the page and
 * moves nothing in it. It is as wide as the button at least, and as high as there is room for.
 */
export function Select<Choice extends SelectChoice>({
  label,
  showLabel = false,
  choices,
  selected,
  onSelect,
  placeholder = "",
  filter,
  describedBy,
  isDisabled = false,
  ref,
  defaultOpen = false,
}: SelectProps<Choice>) {
  const labelId = useId();
  const nameId = useId();
  // A dialog has the ground of a popover, from which its list must stand out.
  const isOverDialog = useContext(OverlayTriggerStateContext) !== null;
  const button = useObjectRef(ref);
  const list = useRef<HTMLDivElement>(null);
  const [isOpen, setOpen] = useState(false);
  // Not from the first draw: a dialog drawn with it would take the list for a thing outside it, and
  // leave it inert.
  useEffect(() => {
    if (!defaultOpen) return undefined;
    const frame = requestAnimationFrame(() => {
      // As a press would, so that focus has the button to go back to.
      button.current?.focus();
      setOpen(true);
    });
    return () => cancelAnimationFrame(frame);
  }, [defaultOpen, button]);
  const [hasFilter, setHasFilter] = useState(filter !== undefined);
  const [typed, setTyped] = useState("");
  /** The list's size before anything was typed, which it keeps, so it and the field over it stay put. */
  const [size, setSize] = useState({});
  /** One that can't be used was pressed, for which React Aria closes the list as for any other. */
  const wasRefused = useRef(false);
  /** Whether the keys have moved through the list since it opened or was last narrowed. */
  const hasStepped = useRef(false);
  const chosen = choices.find(({ id }) => id === selected);
  const narrows = filter !== undefined && hasFilter;
  const shown = narrows && typed !== "" ? filter.find(choices, typed) : choices;

  const change = (opens: boolean) => {
    const stays = wasRefused.current;
    wasRefused.current = false;
    if (stays) return;
    setOpen(opens);
    if (!opens) return;
    setHasFilter(filter !== undefined);
    setTyped("");
    setSize({});
    hasStepped.current = false;
  };
  const choose = (choice: Choice) => {
    setOpen(false);
    if (choice.id !== selected) onSelect(choice);
  };
  const onFilterKeyDown = (event: KeyboardEvent) => {
    if (STEPS.has(event.key)) hasStepped.current = true;
    if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
    if (typed === "" || hasStepped.current) return;
    // What was typed says which: React Aria is on it only half a second later, and on none once
    // something is taken out again.
    event.preventDefault();
    event.stopPropagation();
    const [first] = shown;
    if (first !== undefined && first.problem == null) choose(first);
  };

  const options = (
    <ListBox
      ref={list}
      className="select-list"
      style={size}
      renderEmptyState={() => <p className="select-none">{narrows ? filter.none : ""}</p>}
    >
      {shown.map((choice) => (
        <Option key={choice.id} choice={choice} />
      ))}
    </ListBox>
  );
  return (
    <AriaSelect
      {...CHOOSES_CLOSED}
      className="select"
      aria-labelledby={labelId}
      selectedKey={selected}
      isDisabled={isDisabled}
      isOpen={isOpen && !isDisabled}
      onOpenChange={change}
      allowsEmptyCollection
      onSelectionChange={(key) => {
        const choice = choices.find(({ id }) => id === key);
        if (choice === undefined) return;
        if (choice.problem == null) onSelect(choice);
        else wasRefused.current = true;
      }}
    >
      {showLabel && (
        <span aria-hidden="true" className="select-label">
          {label}
        </span>
      )}
      <Button
        ref={button}
        aria-labelledby={nameId}
        {...(describedBy === undefined ? {} : { "aria-describedby": describedBy })}
      >
        <span id={nameId} className="select-chosen">
          <span className="visually-hidden">
            <span id={labelId}>{label}</span>:{" "}
          </span>
          {chosen === undefined ? placeholder : chosen.label}
          {chosen?.tag !== undefined && <> {chosen.tag}</>}
        </span>
        <Icon name="chevron-down" size="sm" />
      </Button>
      <Popover
        offset={4}
        className={`popover select-popover${showLabel ? " select-popover-field" : ""}`}
        {...(isOverDialog ? { "data-over-dialog": true } : {})}
      >
        {narrows ? (
          <Autocomplete
            inputValue={typed}
            onInputChange={(value) => {
              if (typed === "" && list.current !== null) {
                const { offsetWidth, offsetHeight } = list.current;
                setSize({ inlineSize: offsetWidth, blockSize: offsetHeight });
              }
              hasStepped.current = false;
              setTyped(value);
            }}
          >
            <div className="select-filter" onKeyDownCapture={onFilterKeyDown}>
              <TextField aria-label={filter.label} autoFocus={!isTouch()}>
                <Input
                  role="combobox"
                  aria-expanded="true"
                  placeholder={filter.label}
                  autoCapitalize="off"
                  autoCorrect="off"
                  spellCheck={false}
                />
              </TextField>
            </div>
            {options}
            <LiveStatus text={typed === "" ? "" : found(shown.length)} />
          </Autocomplete>
        ) : (
          options
        )}
      </Popover>
    </AriaSelect>
  );
}

/** React Aria's own disabled option can't be reached by the keys, so this one only says that it is. */
const unusable: NonNullable<ListBoxItemProps["render"]> = (props) =>
  "href" in props ? <a {...props} aria-disabled="true" /> : <div {...props} aria-disabled="true" />;

function Option({ choice }: { choice: SelectChoice }) {
  const { id, label, tag, note, problem, startsGroup = false } = choice;
  const says = problem ?? note;
  return (
    <ListBoxItem
      id={id}
      textValue={label}
      className={startsGroup ? "select-item select-item-under-line" : "select-item"}
      {...(problem == null ? {} : { render: unusable })}
    >
      {({ isSelected }) => (
        <>
          <span className="select-item-check">{isSelected && <Icon name="check" size="sm" />}</span>
          <span className="select-item-text">
            <Text slot="label" className="select-item-label">
              {label}
              {tag !== undefined && <> {tag}</>}
            </Text>
            {says != null && (
              <>
                {" "}
                <Text slot="description" className="select-item-note">
                  {says}
                </Text>
              </>
            )}
          </span>
        </>
      )}
    </ListBoxItem>
  );
}
