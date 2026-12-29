import { useEffect, useEffectEvent, useRef, useState } from "react";
import {
  Autocomplete,
  Button as AriaButton,
  Dialog as AriaDialog,
  Header,
  Input,
  Label,
  Menu,
  MenuItem,
  MenuSection,
  Modal,
  ModalOverlay,
  Text,
  TextField,
  type TextFieldProps,
} from "react-aria-components";
import { Button } from "./Button.tsx";
import { useKeepFocus } from "./keep-focus.ts";
import { Icon } from "./Icon.tsx";
import { Kbd } from "./Kbd.tsx";
import { canonical } from "./keys.ts";
import { LiveStatus } from "./LiveStatus.tsx";
import {
  HELP_SCOPE,
  hintFor,
  type PaletteScope,
  parseScope,
  placeholderFor,
  scopeRows,
} from "./palette-scope.ts";

/** One thing the palette can go to or do. */
export interface PaletteItem {
  /** Unique across every group the palette shows at once. */
  readonly id: string;
  readonly label: string;
  readonly detail?: string;
  /** The label and the detail as they are read out, where that isn't as they are drawn. */
  readonly said?: { readonly label?: string; readonly detail?: string };
  /** The key that does the same from anywhere, as key maps write chords. */
  readonly chord?: string;
  /** What its first column says; its group's label unless set. */
  readonly kind?: string;
}

/** Items of one kind, in the order they are shown. */
export interface PaletteGroup {
  readonly id: string;
  /** The kind, as each row's first column and the group's heading say: "Agent". */
  readonly label: string;
  readonly items: readonly PaletteItem[];
  /** Whether it comes after the others are shown. It stands below them all, so it moves none. */
  readonly isLate?: boolean;
}

export interface CommandPaletteProps {
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  /** The dialog's and the field's name: "Go to". */
  label: string;
  /** The scopes it can be narrowed to, besides its own `?`, which lists them. */
  scopes: readonly PaletteScope[];
  /** What matches `query` in `scope`, or in every scope when none is chosen. */
  results: (query: string, scope: PaletteScope | undefined) => readonly PaletteGroup[];
  /**
   * Whether the late groups for `query` are still to come. What `results` has of them until then is of
   * the query before: it is shown, so that the list keeps its height, and can't be picked.
   */
  isWaiting?: (query: string, scope: PaletteScope | undefined) => boolean;
  /** Told what is typed, at opening and at each change. */
  onSearch?: (query: string, scope: PaletteScope | undefined) => void;
  /** The picked item's id. The palette stays open; whoever opened it closes it. */
  onAction: (id: string) => void;
  /** Draw chords for Apple's keyboards; the device's own by default. */
  apple?: boolean;
  /** Typed in at opening, prefix and all, as a story shows it. */
  defaultQuery?: string;
}

/**
 * Goes to anything and runs any action: a field, narrowed by a scope's prefix to a chip, over a
 * list grouped by kind. Focus stays in the field while the arrows move through the list, Enter
 * picks, and Escape closes. It knows no feature: `results` says what each query finds.
 */
export function CommandPalette({ isOpen, onOpenChange, ...body }: CommandPaletteProps) {
  return (
    <ModalOverlay
      isDismissable
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      className="modal-overlay command-palette-overlay"
    >
      <Modal className="modal command-palette">
        <AriaDialog aria-label={body.label} className="command-palette-dialog">
          <Palette {...body} />
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}

type PaletteProps = Omit<CommandPaletteProps, "isOpen" | "onOpenChange">;

const NONE = "Nothing matches.";
const SEARCHING = "Searching…";

const countText = (count: number) =>
  count === 0 ? NONE : count === 1 ? "1 result" : `${count} results`;

/** The `?` list as a group: each scope, picked to narrow to it. */
const helpGroup = (scopes: readonly PaletteScope[], query: string): PaletteGroup => ({
  id: HELP_SCOPE.key,
  label: HELP_SCOPE.name,
  items: scopeRows(scopes, query).map((row) => ({
    id: row.scope.key,
    label: row.scope.name,
    detail: row.detail,
    kind: row.scope.char,
  })),
});

/**
 * What is shown while the pointer is over the list: what was `held` as it came, and below that the late
 * groups, should they have come since.
 */
function kept(held: Shown | undefined, fresh: Shown): Shown {
  if (held === undefined || held.text !== fresh.text || held.scope !== fresh.scope) return fresh;
  if (!held.isWaiting || fresh.isWaiting) return held;
  const own = held.groups.filter(({ isLate }) => isLate !== true);
  return { ...fresh, groups: [...own, ...fresh.groups.filter(({ isLate }) => isLate === true)] };
}

/** The palette's body, drawn afresh at each opening, so it starts empty and unscoped each time. */
function Palette({
  label,
  scopes,
  results,
  isWaiting,
  onSearch,
  onAction,
  apple,
  defaultQuery = "",
}: PaletteProps) {
  useKeepFocus();
  const [initial] = useState(
    () =>
      parseScope(defaultQuery, [...scopes, HELP_SCOPE]) ?? {
        scope: undefined,
        query: defaultQuery,
      },
  );
  const [text, setText] = useState(initial.query);
  const [scope, setScope] = useState<PaletteScope | undefined>(initial.scope);
  // What was shown as the pointer came over the list: kept while it stays there and the query
  // doesn't change, so rows that change under it can't move what it is about to press.
  const [held, setHeld] = useState<Shown>();
  /** Whether Enter was pressed before there was anything to pick. */
  const [entered, setEntered] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const helping = scope?.key === HELP_SCOPE.key;
  const fresh: Shown = {
    text,
    scope,
    isWaiting: !helping && isWaiting?.(text, scope) === true,
    groups: (helping ? [helpGroup(scopes, text)] : results(text, scope)).filter(
      (group) => group.items.length > 0,
    ),
  };
  const shown = kept(held, fresh);
  const canPick = (group: PaletteGroup) => !shown.isWaiting || group.isLate !== true;
  const pickable = shown.groups.filter(canPick).flatMap((group) => group.items);
  const isEmpty = shown.isWaiting && pickable.length === 0;
  const first = pickable[0]?.id;

  const change = (value: string) => {
    const scoped = scope === undefined ? parseScope(value, [...scopes, HELP_SCOPE]) : undefined;
    setScope((current) => scoped?.scope ?? current);
    setText(scoped?.query ?? value);
    setEntered(false);
  };
  const widen = () => {
    setScope(undefined);
    setEntered(false);
  };
  const unscope = () => {
    widen();
    input.current?.focus();
  };
  const key: TextFieldProps["onKeyDown"] = (event) => {
    if (event.key === "Backspace" && text === "" && scope !== undefined) widen();
    else event.continuePropagation();
    if (event.key === "Enter" && isEmpty && !event.nativeEvent.isComposing) setEntered(true);
  };
  const pick = (id: string) => {
    const chosen = helping ? scopes.find((s) => s.key === id) : undefined;
    if (!helping) onAction(id);
    else if (chosen !== undefined) {
      setScope(chosen);
      setText("");
    }
  };

  const tell = useEffectEvent((query: string, of: PaletteScope | undefined) =>
    onSearch?.(query, of),
  );
  useEffect(() => {
    tell(text, scope);
  }, [text, scope]);
  const isDue = entered && !isEmpty;
  const pickFirst = useEffectEvent(() => {
    if (first !== undefined) onAction(first);
  });
  useEffect(() => {
    if (isDue) pickFirst();
  }, [isDue]);

  return (
    <Autocomplete inputValue={text} onInputChange={change}>
      <div className="command-palette-head">
        {scope !== undefined && (
          <AriaButton
            className="command-palette-chip"
            aria-label={`Remove the ${scope.name} filter`}
            onPress={unscope}
          >
            {scope.name}
            <Icon name="x" size="sm" />
          </AriaButton>
        )}
        <TextField className="command-palette-field" aria-label={label} onKeyDown={key} autoFocus>
          <Label className="visually-hidden">{label}</Label>
          <Input
            ref={input}
            className="command-palette-input"
            placeholder={placeholderFor(scopes, scope)}
          />
        </TextField>
        <Button slot="close">Close</Button>
      </div>
      <div
        className="command-palette-list"
        onPointerEnter={() => setHeld(fresh)}
        onPointerLeave={() => setHeld(undefined)}
      >
        {/* Drawn afresh for each scope, so its first row is the active one, as at opening. */}
        <Menu
          key={scope?.key ?? ""}
          autoFocus="first"
          aria-label={label}
          className="command-palette-menu"
          onAction={(id) => typeof id === "string" && pick(id)}
          renderEmptyState={() => (
            <p className="command-palette-empty">{isEmpty ? SEARCHING : NONE}</p>
          )}
        >
          {shown.groups.map((group) => (
            <MenuSection key={group.id} id={group.id}>
              <Header className="visually-hidden">{group.label}</Header>
              {group.items.map((item) => (
                <Row
                  key={item.id}
                  item={item}
                  kind={item.kind ?? group.label}
                  isDisabled={!canPick(group)}
                  apple={apple}
                />
              ))}
            </MenuSection>
          ))}
        </Menu>
      </div>
      <div className="command-palette-foot">
        <span>↑ ↓ to move</span>
        <span>Enter to open</span>
        <span>Esc to close</span>
        <span className="command-palette-hint">{hintFor(scopes, scope, text)}</span>
      </div>
      <LiveStatus text={isEmpty ? SEARCHING : countText(pickable.length)} />
    </Autocomplete>
  );
}

/** What the list shows for one query in one scope. */
interface Shown {
  readonly text: string;
  readonly scope: PaletteScope | undefined;
  readonly groups: readonly PaletteGroup[];
  readonly isWaiting: boolean;
}

function Said({ drawn, said }: { drawn: string; said: string | undefined }) {
  if (said === undefined || said === drawn) return drawn;
  return (
    <>
      <span aria-hidden="true">{drawn}</span>
      <span className="visually-hidden">{said}</span>
    </>
  );
}

function Row({
  item,
  kind,
  isDisabled,
  apple,
}: {
  item: PaletteItem;
  kind: string;
  isDisabled: boolean;
  apple: boolean | undefined;
}) {
  return (
    <MenuItem
      id={item.id}
      isDisabled={isDisabled}
      textValue={item.said?.label ?? item.label}
      className="command-palette-item"
    >
      <span className="command-palette-kind" aria-hidden="true">
        {kind}
      </span>
      <Text slot="label" className="command-palette-label">
        <Said drawn={item.label} said={item.said?.label} />
      </Text>
      {item.detail !== undefined && (
        <Text slot="description" className="command-palette-detail">
          <Said drawn={item.detail} said={item.said?.detail} />
        </Text>
      )}
      {item.chord !== undefined && canonical(item.chord, "app") !== null && (
        <Kbd chord={item.chord} apple={apple} />
      )}
    </MenuItem>
  );
}
