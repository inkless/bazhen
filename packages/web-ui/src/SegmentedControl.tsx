import type { Key, ReactNode } from "react";
import { Radio, RadioGroup, Tab, TabList, TabPanel, Tabs } from "react-aria-components";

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
        /** The id of words that say more of the choice, read out with its label. */
        describedBy?: string;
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
        {/* One for each segment: a panel kept from tab to tab keeps its first id, which no tab names. */}
        <TabPanel key={selected} id={selected} className="tab-panel">
          {props.children}
        </TabPanel>
      </Tabs>
    );
  }
  // A radio that can't take focus leaves none in the tab order, and the group out of reach, so a
  // choice that is disabled or gone is drawn as no choice, entered at the first enabled radio.
  const reachable = items.some((item) => item.id === selected && item.isDisabled !== true);
  return (
    <RadioGroup
      aria-label={label}
      {...(props.describedBy === undefined ? {} : { "aria-describedby": props.describedBy })}
      className="segmented"
      orientation="horizontal"
      value={reachable ? selected : null}
      onChange={(value) => {
        const id = idOf(value);
        if (id !== undefined) onSelect(id);
      }}
    >
      {items.map((item) => (
        <Radio key={item.id} value={item.id} {...segmentProps(item)}>
          <SegmentLabel label={item.label} count={item.count} />
        </Radio>
      ))}
    </RadioGroup>
  );
}
