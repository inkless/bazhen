import { Button } from "@bazhen/web-ui/Button.tsx";
import {
  type CodeViewDiffItem,
  createCSSVariablesTheme,
  type FileDiffMetadata,
  preloadHighlighter,
  processFile,
  registerCustomTheme,
} from "@pierre/diffs";
import { CodeView, type CodeViewHandle } from "@pierre/diffs/react";
import {
  type Ref,
  type RefObject,
  useCallback,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { FileCounts } from "./FileCounts.tsx";
import { type FileRow, filesWord, readAt } from "./files.ts";
import { languageOf } from "./languages.ts";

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

const OPTIONS = {
  theme: THEME,
  overflow: "wrap",
  diffStyle: "unified",
  diffIndicators: "classic",
  hunkSeparators: "simple",
  stickyHeaders: true,
  itemMetrics: METRICS,
  unsafeCSS: UNMIXED,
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

type Item = CodeViewDiffItem;

function itemOf(row: FileRow, opened: ReadonlySet<string>): Item[] {
  const lines = linesOf(row) ?? NO_LINES;
  if (lines === undefined) return [];
  const collapsed = row.instead !== null && !opened.has(row.id);
  const version = versionOf(JSON.stringify([row, collapsed]));
  return [{ id: row.id, type: "diff", fileDiff: lines, collapsed, version }];
}

/** A file's head: its repository's name first where that starts there, and what stands for its lines. */
function FileHead({
  row: { id, file, heads, instead, isClosed },
  isOpen,
  onToggle,
  onHeight,
}: {
  row: FileRow;
  isOpen: boolean;
  onToggle: () => void;
  onHeight: (id: string, height: number) => void;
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
          {isClosed && (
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

/** Brings a file's head to the top. */
export type ChangesCodeHandle = { readonly goTo: (id: string) => void };

export type ChangesCodeProps = {
  rows: readonly FileRow[];
  /** Told the file being read, as the changes are scrolled. */
  onRead?: ((id: string | null) => void) | undefined;
  ref?: Ref<ChangesCodeHandle>;
};

/** The lines of every file that changed, one under another, drawn only as they are scrolled to. */
export function ChangesCode({ rows, onRead, ref }: ChangesCodeProps) {
  const [opened, setOpened] = useState<ReadonlySet<string>>(new Set());
  const items = useMemo(() => rows.flatMap((row) => itemOf(row, opened)), [rows, opened]);
  const byId = useMemo(() => new Map(rows.map((row) => [row.id, row])), [rows]);
  const view = useRef<CodeViewHandle<undefined, undefined>>(null);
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
  const toggle = (id: string) => {
    const next = new Set(opened);
    if (!next.delete(id)) next.add(id);
    setOpened(next);
  };
  return (
    <CodeView
      ref={view}
      className="changes-code"
      containerRef={scroller}
      items={items}
      options={OPTIONS}
      onScroll={tell}
      renderCustomHeader={({ id }) => {
        const row = byId.get(id);
        return row === undefined ? null : (
          <FileHead
            row={row}
            isOpen={opened.has(id)}
            onToggle={() => toggle(id)}
            onHeight={place}
          />
        );
      }}
    />
  );
}
