import { Button } from "@bazhen/web-ui/Button.tsx";
import {
  type CodeViewDiffItem,
  type CodeViewLineSelection,
  type CodeViewOptions,
  type SelectedLineRange,
  createCSSVariablesTheme,
  type FileDiffMetadata,
  preloadHighlighter,
  processFile,
  registerCustomTheme,
} from "@pierre/diffs";
import { CodeView, type CodeViewHandle } from "@pierre/diffs/react";
import {
  type ReactNode,
  type Ref,
  type RefObject,
  useCallback,
  useEffect,
  useEffectEvent,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { AgentComments, CommentActions, LinePlace } from "../../../subjects/comments.ts";
import { CommentField, CommentNote } from "./Comments.tsx";
import { type DiffLine, diffLines, found, quoted, type Span, spanOf } from "./diff-lines.ts";
import { FileCounts } from "./FileCounts.tsx";
import { type FileRow, fileId, filesWord, readAt } from "./files.ts";
import { languageOf } from "./languages.ts";
import { type LineAt, useLineKeys } from "./line-keys.ts";
import { type Note, type Noted, notesOf, placedUnder } from "./notes.ts";

const THEME = "bazhen";
const COLOURS = createCSSVariablesTheme({
  name: THEME,
  fontStyle: false,
  variableDefaults: {
    foreground: "var(--color-text)",
    background: "var(--color-bg)",
    "token-comment": "var(--color-text-secondary)",
    "token-keyword": "var(--color-role-purple)",
    "token-function": "var(--color-accent)",
    "token-string": "var(--color-tone-positive-fg)",
    "token-string-expression": "var(--color-tone-positive-fg)",
    "token-constant": "var(--color-role-cyan)",
    "token-parameter": "var(--color-text)",
    "token-punctuation": "var(--color-text-secondary)",
    "token-link": "var(--color-link)",
  },
});
registerCustomTheme(THEME, () => Promise.resolve(COLOURS), "diffs");

/** A head's height on one line, until it has told its own: the library measures lines, not heads. */
const METRICS = { hunkLineCount: 1, lineHeight: 20, diffHeaderHeight: 37 } as const;

/** The library mixes a line's colour into the page's; the tokens are what it lies on. */
const UNMIXED = "[data-line][data-line-type^=change] { --mix-light: 0%; --mix-dark: 0%; }";

const FOCUSED = `[data-line]:focus-visible {
  outline: var(--focus-ring-width) var(--focus-ring-style) var(--color-focus-ring);
  outline-offset: calc(-1 * var(--focus-ring-width));
}`;

/** The number of the line that shows a +. */
const OFFERS = "data-offers-comment";

/**
 * The + is drawn in the number's own cell, so a press or a drag that begins on it begins on the
 * number. It is as wide as the room the library leaves before the digits, however many they are.
 * The library's own + stays at the picked lines for as long as a field is open.
 */
const PLUS = `[data-column-number] { padding-inline-start: calc(var(--changes-edge) + 2ch); }
[data-column-number][${OFFERS}]::after {
  content: "";
  position: absolute;
  inset-block-start: calc((1lh - 2ch) / 2);
  inset-inline-start: var(--changes-edge);
  box-sizing: border-box;
  inline-size: 2ch;
  block-size: 2ch;
  border: var(--stroke-hairline) solid var(--color-border);
  border-radius: var(--radius-xs);
  background:
    linear-gradient(var(--color-text) 0 0) center / 7px 1px no-repeat,
    linear-gradient(var(--color-text) 0 0) center / 1px 7px no-repeat,
    var(--color-surface-raised);
}
[data-column-number][${OFFERS}]:hover::after { background-color: var(--color-surface-hover); }
[data-interactive-lines] [data-line] { cursor: auto; }`;

const OPTIONS = {
  theme: THEME,
  overflow: "wrap",
  diffStyle: "unified",
  diffIndicators: "classic",
  hunkSeparators: "simple",
  stickyHeaders: true,
  itemMetrics: METRICS,
  unsafeCSS: UNMIXED + FOCUSED + PLUS,
  enableLineSelection: true,
  layout: { gap: 0, paddingTop: 0, paddingBottom: 0 },
} as const;

/** A number that changes with `text`: the library draws a file again only as its version does. */
function versionOf(text: string): number {
  let hash = 0;
  for (let at = 0; at < text.length; at += 1) hash = (hash * 31 + text.charCodeAt(at)) | 0;
  return hash;
}

/** A file of no lines, for one whose lines aren't there. */
const lineless = (path: string) => `diff --git a/${path} b/${path}\n`;

/** The lines of `row`'s file, as git's diff gives them; null where the library can't read those. */
function linesOf({ file }: FileRow): FileDiffMetadata | null {
  const { path, text } = file;
  const read = processFile(text ?? lineless("file"), { isGitDiff: true });
  return read === undefined ? null : { ...read, name: path, lang: languageOf(path) };
}

const NO_LINES = processFile(lineless("file"), { isGitDiff: true });

type Item = CodeViewDiffItem<Noted>;

/** A file as it is drawn, before its notes. */
interface DrawnFile {
  readonly item: Item;
  /** Its lines, none where they can't be shown at all. */
  readonly lines: readonly DiffLine[];
}

function drawnOf(row: FileRow): DrawnFile[] {
  const read = linesOf(row);
  const fileDiff = read ?? NO_LINES;
  if (fileDiff === undefined) return [];
  const isShowable = read !== null && (row.instead === null || row.isClosed);
  const version = versionOf(JSON.stringify(row));
  return [
    {
      item: { id: row.id, type: "diff", fileDiff, collapsed: row.instead !== null, version },
      lines: isShowable ? diffLines(row.file.text ?? "") : [],
    },
  ];
}

/** `drawn` with its `notes` in it, or folded: one with a note among its lines never is. */
function itemOf({ item, lines }: DrawnFile, isOpen: boolean, notes: readonly Note[]): Item {
  const isNoted = notes.length > 0 && lines.length > 0;
  const collapsed = item.collapsed === true && !isOpen && !isNoted;
  const annotations = isNoted
    ? notes.map((note) => ({ ...placedUnder(note, lines), metadata: { note } }))
    : [];
  const places = annotations.map(({ side, lineNumber, metadata }) => [
    side,
    lineNumber,
    metadata.note.kind === "comment" ? metadata.note.comment.id : null,
  ]);
  const version = versionOf(JSON.stringify([item.version, collapsed, places]));
  return { ...item, collapsed, annotations, version };
}

/** A file's head: its repository's name first where that starts there, and what stands for its lines. */
function FileHead({
  row: { id, file, heads, instead, isClosed },
  isOpen,
  isKeptOpen,
  onToggle,
  onHeight,
  children,
}: {
  row: FileRow;
  isOpen: boolean;
  /** It can't be folded, as there are comments among its lines. */
  isKeptOpen: boolean;
  onToggle: () => void;
  onHeight: (id: string, height: number) => void;
  /** Comments on a file with no lines to stand among. */
  children: ReactNode;
}) {
  const head = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const element = head.current;
    if (element === null) return undefined;
    const observer = new ResizeObserver(() => {
      onHeight(id, element.getBoundingClientRect().height);
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [id, onHeight]);
  return (
    <div ref={head} className="changes-file">
      {heads !== null && (
        <div className="changes-repository">
          <strong>{heads.name}</strong> {filesWord(heads.counts.files)}{" "}
          <FileCounts {...heads.counts} />
        </div>
      )}
      <div className="changes-file-name">
        <span className="changes-path">
          {file.path}
          {file.from !== undefined && <span className="changes-was">was {file.from}</span>}
        </span>
        {file.change === "deleted" && <span className="changes-was">Deleted</span>}
        <FileCounts added={file.added ?? 0} removed={file.removed ?? 0} />
      </div>
      {instead !== null && (
        <div className="changes-instead">
          <span>{instead}</span>
          {isClosed && !isKeptOpen && (
            <Button
              size="sm"
              variant="quiet"
              aria-label={`${isOpen ? "Hide" : "Show"} the lines of ${file.path}`}
              onPress={onToggle}
            >
              {isOpen ? "Hide" : "Show"}
            </Button>
          )}
        </div>
      )}
      {children}
    </div>
  );
}

/** Calls `then` once `frames` more have been drawn. */
function afterFrames(frames: number, then: () => void) {
  requestAnimationFrame(() => (frames === 1 ? then() : afterFrames(frames - 1, then)));
}

/** Says `element` is busy until the words of `rows` have their colours: they are plain until then. */
function useBusy(element: RefObject<HTMLDivElement | null>, rows: readonly FileRow[]) {
  useEffect(() => {
    const code = element.current;
    let isGone = false;
    const rest = () => {
      if (!isGone) code?.removeAttribute("aria-busy");
    };
    // The library draws its lines again in the frame after what colours them is loaded.
    const loaded = () => afterFrames(2, rest);
    code?.setAttribute("aria-busy", "true");
    const langs = [...new Set(rows.map(({ file }) => languageOf(file.path)))];
    preloadHighlighter({ themes: [THEME], langs }).then(loaded, loaded);
    return () => {
      isGone = true;
    };
  }, [element, rows]);
}

/** Has one line at a time offer a comment: that of `number`, or none. */
function useOffer() {
  const offering = useRef<HTMLElement>(null);
  return useCallback((number: HTMLElement | null) => {
    offering.current?.removeAttribute(OFFERS);
    number?.setAttribute(OFFERS, "");
    offering.current = number;
  }, []);
}

/** Brings a file's head to the top. */
export type ChangesCodeHandle = { readonly goTo: (id: string) => void };

export type ChangesCodeProps = AgentComments & {
  rows: readonly FileRow[];
  act: CommentActions;
  /** Told the file being read, as the changes are scrolled. */
  onRead?: ((id: string | null) => void) | undefined;
  ref?: Ref<ChangesCodeHandle>;
};

const NO_NOTES: readonly Note[] = [];

/** The first and the last line of what the library picked, in the order they were pressed. */
function endsOf({ start, side = "additions", end, endSide = side }: SelectedLineRange) {
  return { from: { side, line: start }, to: { side: endSide, line: end } };
}

/** `span` of `lines` as the library picks them. */
function rangeOf(lines: readonly DiffLine[], { from, to }: Span) {
  const [first, last] = [lines[from], lines[to]];
  if (first === undefined || last === undefined) return null;
  return { start: first.line, side: first.side, end: last.line, endSide: last.side };
}

/**
 * The lines of every file that changed, one under another, drawn only as they are scrolled to, with
 * the comments on them. Pressing a line's number or the + beside it, or dragging over several, opens
 * a field under them.
 */
export function ChangesCode({ rows, comments, draft, act, onRead, ref }: ChangesCodeProps) {
  const [opened, setOpened] = useState<ReadonlySet<string>>(new Set());
  const drawn = useMemo(() => rows.flatMap(drawnOf), [rows]);
  const linesIn = useMemo(() => {
    const byFile = new Map(drawn.map(({ item, lines }) => [item.id, lines]));
    return (id: string) => byFile.get(id) ?? [];
  }, [drawn]);
  // What is typed changes the draft at each key, and nothing here but the field shows it.
  const [draftAt, editing] = [draft?.at, draft?.editing ?? null];
  const notes = useMemo(() => {
    const field = draftAt === undefined ? null : { at: draftAt, text: "", editing };
    return notesOf({ comments, draft: field }, linesIn);
  }, [comments, draftAt, editing, linesIn]);
  const items = useMemo(
    () =>
      drawn.map((file) =>
        itemOf(file, opened.has(file.item.id), notes.get(file.item.id) ?? NO_NOTES),
      ),
    [drawn, opened, notes],
  );
  const files = useMemo(
    () =>
      items.flatMap(({ id, collapsed }) => {
        const lines = linesIn(id);
        return collapsed === true || lines.length === 0 ? [] : [{ id, lines }];
      }),
    [items, linesIn],
  );
  const byId = useMemo(() => new Map(rows.map((row) => [row.id, row])), [rows]);
  const view = useRef<CodeViewHandle<Noted, undefined>>(null);
  const pressed = useRef<string>(null);
  const code = useRef<HTMLDivElement>(null);
  /** The height of each file's head, where the library was told it. */
  const placed = useRef(new WeakMap<object, number>());
  useBusy(code, rows);
  const scroller = useCallback((element: HTMLDivElement | null) => {
    code.current = element;
    if (element === null) return;
    // It is scrolled by keys too, so it has to be one that takes focus and has a name.
    element.tabIndex = 0;
    element.setAttribute("role", "group");
    element.setAttribute("aria-label", "Changed lines");
    element.setAttribute(
      "aria-description",
      "The up and down arrows go from line to line, with Shift they pick lines, and Enter comments.",
    );
  }, []);
  const tell = (top: number) => {
    const shown = view.current?.getInstance();
    if (shown === undefined || onRead === undefined) return;
    const tops = rows.flatMap(({ id }) => {
      const at = shown.getTopForItem(id);
      return at === undefined ? [] : [{ id, top: at }];
    });
    const at = { top, height: shown.getHeight(), end: shown.getScrollHeight() };
    onRead(readAt(tops, at, pressed.current));
  };
  useImperativeHandle(ref, () => ({
    goTo(id) {
      pressed.current = id;
      onRead?.(id);
      const go = () =>
        view.current?.scrollTo({ type: "item", id, align: "start", behavior: "instant" });
      go();
      // The heads around it tell their heights once drawn, which can move the end it was held to.
      afterFrames(3, () => {
        if (pressed.current === id) go();
      });
    },
  }));
  const place = useCallback((id: string, height: number) => {
    const shown = view.current?.getInstance();
    const file = shown?.getRenderedItems().find((one) => one.id === id)?.instance;
    // It has no height while the panel isn't on the page.
    if (shown === undefined || file === undefined || height === 0) return;
    if ((placed.current.get(file) ?? METRICS.diffHeaderHeight) === height) return;
    placed.current.set(file, height);
    file.setMetrics({ ...METRICS, diffHeaderHeight: height });
    shown.instanceChanged(file, true);
  }, []);

  const [asked, setAsked] = useState(0);
  const answered = useRef(0);
  const takesFocus = (time: number) => {
    const isNew = time > answered.current;
    answered.current = time;
    return isNew;
  };
  const showField = () => {
    setAsked((times) => times + 1);
    afterFrames(2, () =>
      code.current?.querySelector(".changes-field")?.scrollIntoView({ block: "nearest" }),
    );
  };
  const draftId = draft === null ? null : fileId(draft.at);
  const draftSpan =
    (draftId === null ? NO_NOTES : (notes.get(draftId) ?? NO_NOTES)).find(
      ({ kind }) => kind === "writing",
    )?.span ?? null;
  /** Opens the field under `span` of a file: the one already there where the two share a line. */
  const comment = (id: string, span: Span) => {
    const row = byId.get(id);
    const at =
      row && quoted({ repository: row.repository, path: row.file.path }, linesIn(id), span);
    if (!at) return;
    const isShared =
      draftId === id &&
      draftSpan !== null &&
      span.from <= draftSpan.to &&
      draftSpan.from <= span.to;
    showField();
    if (isShared) act.move(at);
    else act.open(at);
  };
  const { picked, setPicked, pressedNumber, onDrawn, focusLine } = useLineKeys({
    view,
    code,
    files,
    onEnter: comment,
  });
  /** Shows what a drag has picked so far. */
  const drag = (selection: CodeViewLineSelection | null) =>
    setPicked(
      selection === null
        ? null
        : { id: selection.id, ...endsOf(selection.range), lines: linesIn(selection.id) },
    );
  /** Whether the lines with the field are that of `at` alone. */
  const isPickedAlone = ({ id, side, line }: LineAt) => {
    const span = spanOf(linesIn(id), { side, line }, { side, line });
    return draftId === id && span?.from === draftSpan?.from && span?.to === draftSpan?.to;
  };
  /**
   * What was picked as the press ended: null for the line already picked, pressed again. The library
   * knows that line by its number alone, which an old and a new line can share.
   */
  const pick = (id: string, range: SelectedLineRange | null) => {
    setPicked(null);
    const number = pressedNumber.current;
    if (range === null && number !== null && !isPickedAlone(number)) {
      const span = spanOf(linesIn(number.id), number, number);
      if (span !== null) comment(number.id, span);
      return;
    }
    if (range === null) {
      if (draft?.text.trim() === "" && draft.editing === null) act.cancel();
      return;
    }
    const { from, to } = endsOf(range);
    const span = spanOf(linesIn(id), from, to);
    if (span !== null) comment(id, span);
  };
  const latestPick = useRef(pick);
  useLayoutEffect(() => {
    latestPick.current = pick;
  });
  const offer = useOffer();
  // The library draws every file anew for options that aren't the same object.
  const options = useMemo(
    (): CodeViewOptions<Noted, undefined> => ({
      ...OPTIONS,
      onPostRender: onDrawn,
      onLineSelected: (range, { item }) => latestPick.current(item.id, range),
      onLineEnter: ({ numberElement }) => offer(numberElement),
      onLineLeave: () => offer(null),
      // A finger points at nothing, so the line it taps offers one.
      onLineClick: ({ numberElement }) => offer(numberElement),
    }),
    [onDrawn, offer],
  );
  const shownSpan =
    picked === null ? draftSpan : spanOf(linesIn(picked.id), picked.from, picked.to);
  const shownId = picked?.id ?? draftId;
  const range =
    shownId === null || shownSpan === null ? null : rangeOf(linesIn(shownId), shownSpan);
  const selected = shownId === null || range === null ? null : { id: shownId, range };

  /** Gives focus back to the lines, as what had it goes: to the last of `span` where that is there. */
  const leave = (id: string, span: Span | null) => {
    const last: LinePlace | undefined = span === null ? undefined : linesIn(id)[span.to];
    afterFrames(2, () => {
      if (last === undefined) code.current?.focus({ preventScroll: true });
      else focusLine({ id, side: last.side, line: last.line });
    });
  };
  /** The first and the last of a note's lines as they are numbered now. */
  const numbered = (note: Note, { from, to }: Span) => {
    const at = note.kind === "writing" ? note.at : note.comment.at;
    const lines = linesIn(fileId(at));
    return { first: lines[from] ?? at.first, last: lines[to] ?? at.last };
  };
  const noteFor = (note: Note) => {
    const now = note.span === null ? null : numbered(note, note.span);
    const isRead = linesIn(fileId(note.kind === "writing" ? note.at : note.comment.at)).length > 0;
    if (note.kind === "writing") {
      const close = (how: () => void) => () => {
        how();
        leave(fileId(note.at), note.span);
      };
      return draft === null ? null : (
        <CommentField
          key="writing"
          draft={draft}
          now={now}
          isRead={isRead}
          asked={asked}
          takesFocus={takesFocus}
          onWrite={act.write}
          onAdd={close(act.add)}
          onCancel={close(act.cancel)}
        />
      );
    }
    const { id, at } = note.comment;
    return (
      <CommentNote
        key={id}
        comment={note.comment}
        now={now}
        isRead={isRead}
        onEdit={() => {
          showField();
          act.edit(id);
        }}
        onRemove={() => {
          act.remove(id);
          leave(fileId(at), note.span);
        }}
      />
    );
  };

  // Only as they are read: following on other changes too, two tabs with different reads would never
  // stop moving each other's.
  const follow = useEffectEvent((read: typeof linesIn) =>
    act.follow((at) => {
      const lines = read(fileId(at));
      const span = found(lines, at);
      const now = span === null ? null : quoted(at, lines, span);
      return now === null || JSON.stringify(now) === JSON.stringify(at) ? at : now;
    }),
  );
  useEffect(() => follow(linesIn), [linesIn]);

  const comeBack = useEffectEvent(() => {
    if (draftId === null) return;
    const last = draftSpan === null ? undefined : linesIn(draftId)[draftSpan.to];
    const go = () =>
      view.current?.scrollTo(
        last === undefined
          ? { type: "item", id: draftId, align: "start", behavior: "instant" }
          : {
              type: "line",
              id: draftId,
              side: last.side,
              lineNumber: last.line,
              align: "center",
              behavior: "instant",
            },
      );
    go();
    afterFrames(3, go);
  });
  useEffect(() => comeBack(), []);

  const toggle = (id: string) => {
    const next = new Set(opened);
    if (!next.delete(id)) next.add(id);
    setOpened(next);
  };
  return (
    <CodeView<Noted>
      ref={view}
      className="changes-code"
      containerRef={scroller}
      items={items}
      options={options}
      selectedLines={selected}
      onSelectedLinesChange={drag}
      onScroll={tell}
      renderAnnotation={(...[{ metadata }]) => noteFor(metadata.note)}
      renderCustomHeader={({ id }) => {
        const row = byId.get(id);
        const noted = notes.get(id) ?? NO_NOTES;
        const hasLines = linesIn(id).length > 0;
        return row === undefined ? null : (
          <FileHead
            row={row}
            isOpen={opened.has(id)}
            isKeptOpen={hasLines && noted.length > 0}
            onToggle={() => toggle(id)}
            onHeight={place}
          >
            {!hasLines && noted.map(noteFor)}
          </FileHead>
        );
      }}
    />
  );
}
