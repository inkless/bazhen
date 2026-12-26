import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { fleetBody, tasksBody, wireAgent } from "../fleet/fleet.fixture.ts";
import { RailFleet } from "../fleet/RailFleet.tsx";
import { FakeApp } from "../app.fixture.tsx";
import { RailShells } from "./RailShells.tsx";
import { NOW, ago, shellsBody, wireShell } from "./shells.fixture.ts";
import { LEAD, presetDefinition, presetsAnswer } from "../../subjects/presets.fixture.ts";
import { ProjectsProvider } from "../../shell/project.tsx";
import { RailLists } from "../../shell/RailLists.tsx";

export default { title: "Rail sidebar", component: RailLists } satisfies StoryMeta;

const PRESETS = [LEAD, presetDefinition("worker")];

type SidebarProps = { agents: number; shells: number; height?: number; phone?: boolean };

/** The rail's two lists in a sidebar `height` high, or as a phone's one list. */
function Sidebar({ agents, shells, height = 760, phone = false }: SidebarProps) {
  const fleet = fleetBody(Array.from({ length: agents }, (_, i) => wireAgent(i + 1)));
  const open = shellsBody(
    Array.from({ length: shells }, (_, i) =>
      wireShell(i + 1, { label: `larkspur · ${i + 1}`, openedAt: ago(600 * (i + 1)) }),
    ),
  );
  return (
    <FakeApp
      presets={PRESETS}
      answer={() => presetsAnswer(PRESETS)}
      serve={({ view }) => ({
        body: view === "agents" ? fleet : view === "shells" ? open : tasksBody({}),
      })}
    >
      <ProjectsProvider>
        <div
          data-size={phone ? "compact" : "large"}
          style={{
            display: "flex",
            flexDirection: "column",
            blockSize: height,
            maxInlineSize: phone ? 390 : 340,
            padding: "var(--space-8)",
            background: "var(--color-surface-rail)",
          }}
        >
          <RailLists>
            <RailFleet now={NOW} />
            <RailShells now={NOW} />
          </RailLists>
        </div>
      </ProjectsProvider>
    </FakeApp>
  );
}

/** Few of each: the shells stand at the bottom, apart from the agents. */
export const Few = () => <Sidebar agents={2} shells={2} />;

/** Many of each: the shells stop at their most, and each list scrolls on its own. */
export const Many = () => <Sidebar agents={12} shells={14} />;

/** No standalone shell: the head alone stands at the bottom. */
export const NoShells = () => <Sidebar agents={2} shells={0} />;

/** Too low for both: the sidebar scrolls as one. */
export const Low = () => <Sidebar agents={12} shells={14} height={420} />;

/** A phone's one list, the shells after the agents. */
export const Phone = () => <Sidebar agents={3} shells={3} height={720} phone />;
