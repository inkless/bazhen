import { type ReactNode, createContext, use, useCallback, useMemo } from "react";
import type { Route } from "../../shell/routes.ts";
import type { FolderFile, FolderFiles, Read } from "../../subjects/task-files.ts";
import { ChartsContext, useCharts } from "../task-files/charts/charts.ts";
import { fileRoute } from "../task-files/folder.ts";
import { useHeadings } from "../task-files/headings.ts";
import { Markdown } from "../task-files/Markdown.tsx";
import { type Page, readMarkdown } from "../task-files/page.ts";
import { PicturesContext, picturesOf, usePictures } from "../task-files/pictures.ts";
import type { ReadTask } from "./TaskPage.tsx";

/** What a text of the page is drawn from: each text read, and the way to a file of the task's folder. */
type Drawing = {
  readonly pages: ReadonlyMap<string, Page | undefined>;
  readonly routeTo: (path: string) => Route | undefined;
  /** The level of the headings the texts stand under. */
  readonly under: number;
};

const TextsContext = createContext<Drawing>({
  pages: new Map(),
  routeTo: () => undefined,
  under: 2,
});

const NO_FILES: readonly FolderFile[] = [];

/** The task's texts start in its folder, so what they link to is named from there. */
const FOLDER = "";

export type TextsProps = {
  task: ReadTask;
  files: Read<FolderFiles> | undefined;
  /** The level of the headings they stand under. */
  under?: number;
  children: ReactNode;
};

/**
 * Reads the texts of a task's page once for all of it: what they show of the task's folder is read
 * within one page's limits, however many of them show it.
 */
export function Texts({ task: { card, notes }, files, under = 2, children }: TextsProps) {
  const { brief, note } = card;
  const list = files !== undefined && "data" in files ? files.data?.files : undefined;
  const pages = useMemo(() => {
    const texts = [note ?? [], brief, notes.map(({ text }) => text)].flat(2);
    return new Map(texts.map((text) => [text, readMarkdown(text, { areLinesKept: true })]));
  }, [note, brief, notes]);
  const wanted = useMemo(() => {
    const all = new Map<string, number>();
    for (const page of pages.values()) {
      if (page === undefined) continue;
      for (const [path, times] of picturesOf(page, FOLDER)) {
        all.set(path, (all.get(path) ?? 0) + times);
      }
    }
    return all;
  }, [pages]);
  const { pictures } = usePictures(list ?? NO_FILES, wanted);
  const { charts } = useCharts(pages);
  const routes = useMemo(() => new Map(list?.map((file) => [file.path, fileRoute(file)])), [list]);
  const routeTo = useCallback((path: string): Route | undefined => routes.get(path), [routes]);
  const drawing = useMemo(() => ({ pages, routeTo, under }), [pages, routeTo, under]);
  return (
    <TextsContext value={drawing}>
      <PicturesContext value={pictures}>
        <ChartsContext value={charts}>{children}</ChartsContext>
      </PicturesContext>
    </TextsContext>
  );
}

/** What a person or an agent wrote, drawn as Markdown, or as it is written where that is too much. */
export function Text({ children: text }: { children: string }) {
  const { pages, routeTo, under } = use(TextsContext);
  const { idOf, goTo } = useHeadings();
  const page = pages.get(text);
  if (page === undefined) return <p className="task-text">{text}</p>;
  return (
    <Markdown
      page={page}
      path={FOLDER}
      under={under}
      idOf={idOf}
      routeTo={routeTo}
      onHeading={goTo}
    />
  );
}
