import { Overlaid, Pressed, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { EVERY } from "../../shell/project.tsx";
import { ProjectSwitch } from "./ProjectSwitch.tsx";
import { ListPage, ListSection } from "./ListPage.tsx";

export default {
  title: "Project switch",
  component: ProjectSwitch,
  overlay: true,
} satisfies StoryMeta;

const LONG = "a-project-whose-folder-has-a-name-far-too-long-for-the-head-of-a-page";

const FOUR = ["larkspur", "field-notes", "quince", "No project"];

const TWENTY =
  `larkspur field-notes quince ${LONG} harbour almanac teasel northwind copperleaf saltmarsh
  juniper ferry orchard lantern meadow tidewater bramble slate willow`
    .split(/\s+/)
    .concat("No project");

type ShownProps = { names: readonly string[]; selected?: string; isOpen?: true };

/** The switch in a page's head, open or not. */
function Shown({ names, selected = EVERY.id, isOpen }: ShownProps) {
  const page = (
    <Overlaid>
      <div style={{ display: "flex", flexDirection: "column", height: "90vh" }}>
        <ListPage
          title="Notebook"
          sections="Folders of the notebook"
          choice={
            <ProjectSwitch
              title="Show files of"
              projects={names.map((name) => ({ id: name, name }))}
              selected={selected}
              onSelect={() => undefined}
            />
          }
          search={{ label: "Find a file by name", value: "", onChange: () => undefined }}
        >
          <ListSection id="one" title="research">
            <p>Nothing here.</p>
          </ListSection>
        </ListPage>
      </div>
    </Overlaid>
  );
  if (isOpen === undefined) return page;
  const name = selected === EVERY.id ? "All projects" : selected;
  return (
    <Pressed names={[`Project: ${name}`]} until="[role=dialog]:focus-within">
      {page}
    </Pressed>
  );
}

/** Four projects to choose from. */
export const Four = () => <Shown names={FOUR} isOpen />;

/** Twenty, which scroll in the dialog, one of a name longer than its row. */
export const Twenty = () => <Shown names={TWENTY} isOpen />;

/** A name too long for the head is cut there. */
export const LongName = () => <Shown names={TWENTY} selected={LONG} />;
