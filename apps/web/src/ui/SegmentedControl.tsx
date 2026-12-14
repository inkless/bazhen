import type { Key, ReactNode } from "react";
import {
  Tab,
  TabList,
  TabPanel,
  Tabs,
  ToggleButton,
  ToggleButtonGroup,
} from "react-aria-components";

export interface Segment<Id extends string> {
  readonly id: Id;
  readonly label: string;
  /** How many the segment holds, read out with its label. */
  readonly count?: number;
  readonly isDisabled?: boolean;
}

type Shared<Id extends string> = {
  label: string;
  items: readonly Segment<Id>[];
  selected: Id;
  onSelect: (id: Id) => void;
};

export type SegmentedControlProps<Id extends string> = Shared<Id> &
  (
    | {
        /** It switches panels: a tab list, with the selected segment's panel as `children`. */
        mode: "tabs";
        children: ReactNode;
      }
    | {
        /** It picks a value or filters a list: a radio group. */
        mode: "radio";
        children?: never;
      }
  );

function SegmentLabel({ label, count }: { label: string; count: number | undefined }) {
  if (count === undefined) return label;
  return (
    <>
      {label}
      <span className="segment-count" aria-hidden="true">
        {count}
      </span>
    </>
  );
}

/** A segment's own props: "Waiting, 3" names one with a count, as the count isn't read out apart. */
const segmentProps = ({ label, count, isDisabled = false }: Segment<string>) => ({
  isDisabled,
  className: "segment",
  ...(count === undefined ? {} : { "aria-label": `${label}, ${String(count)}` }),
});

/**
 * Two to five views of one thing, one of them chosen. One tab stop; the arrows move and select.
 * As tabs, only the selected segment's panel is drawn.
 */
export function SegmentedControl<Id extends string>(props: SegmentedControlProps<Id>) {
  const { label, items, selected, onSelect } = props;
  const idOf = (key: Key) => items.find((item) => item.id === String(key))?.id;
  if (props.mode === "tabs") {
    return (
      <Tabs
        selectedKey={selected}
        onSelectionChange={(key) => {
          const id = idOf(key);
          if (id !== undefined) onSelect(id);
        }}
      >
        <TabList aria-label={label} className="segmented">
          {items.map((item) => (
            <Tab key={item.id} id={item.id} {...segmentProps(item)}>
              <SegmentLabel label={item.label} count={item.count} />
            </Tab>
          ))}
        </TabList>
        <TabPanel id={selected} className="tab-panel">
          {props.children}
        </TabPanel>
      </Tabs>
    );
  }
  // React Aria's group moves focus on the arrows but leaves the selection; a radio group's
  // selection follows its focus, so a segment is chosen as it takes focus.
  return (
    <ToggleButtonGroup
      aria-label={label}
      className="segmented"
      selectionMode="single"
      disallowEmptySelection
      selectedKeys={[selected]}
      onSelectionChange={(keys) => {
        const id = items.find((item) => keys.has(item.id))?.id;
        if (id !== undefined) onSelect(id);
      }}
    >
      {items.map((item) => (
        <ToggleButton
          key={item.id}
          id={item.id}
          onFocus={() => {
            if (item.id !== selected) onSelect(item.id);
          }}
          {...segmentProps(item)}
        >
          <SegmentLabel label={item.label} count={item.count} />
        </ToggleButton>
      ))}
    </ToggleButtonGroup>
  );
}
