import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { NOW, ago } from "../fleet/fleet.fixture.ts";
import { readTask, taskBody } from "../tasks/tasks.fixture.ts";
import { ReaderScreen } from "./ReaderScreen.tsx";
import { PAGE, PLAN, fileAt, holding } from "./task-files.fixture.ts";

export default { title: "Task's file", component: ReaderScreen } satisfies StoryMeta;

const TASK = taskBody(readTask({ card: { title: "Keep the cart when a payment fails" } }));
const FILES = [
  fileAt("plan.md", { modifiedAt: ago(240) }),
  fileAt("notes.md", { bytes: 6_540 }),
  fileAt("handoff.md", { bytes: 3_080 }),
  fileAt("files/compare.html", { bytes: 812 }),
  fileAt("files/before.png", { bytes: 217_000, modifiedAt: ago(7200) }),
  fileAt("scratch/run.log", { bytes: 1_468_006, modifiedAt: ago(10_800) }),
  fileAt("scratch/totals.csv", { bytes: 96 }),
];
const TEXTS = {
  "plan.md": PLAN,
  "files/before.png": "PNG\0",
  "files/compare.html": PAGE,
  "scratch/totals.csv": "payment,before,after\nsettled,0,0\nrefused,0,3\n",
};

const Shown = ({ path, more = false }: { path: string; more?: boolean }) => (
  <FakeApp answer={holding(FILES, TEXTS, more)} serve={() => ({ body: TASK })}>
    <div style={{ display: "flex", flexDirection: "column", height: "90vh" }}>
      <ReaderScreen id={wireId("task", 1)} path={path} now={NOW} />
    </div>
  </FakeApp>
);

/** A page of Markdown, with a part of each kind that is drawn. */
export const Markdown = () => <Shown path="plan.md" />;

/** A page of HTML, in a frame that runs and loads nothing. */
export const Html = () => <Shown path="files/compare.html" />;

/** Any other text, as it is; the list may not be whole. */
export const Text = () => <Shown path="scratch/totals.csv" more />;

/** One that isn't text. */
export const NotText = () => <Shown path="files/before.png" />;

/** One larger than is read. */
export const TooLarge = () => <Shown path="scratch/run.log" />;

/** An address of no file the list names. */
export const Missing = () => <Shown path="../../secret.txt" />;
