import { Button } from "@bazhen/web-ui/Button.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { Menu } from "@bazhen/web-ui/Menu.tsx";

export type ChoiceProps<Id extends string> = {
  /** What is chosen, read out before the choice. */
  label: string;
  options: readonly { readonly id: Id; readonly label: string }[];
  selected: Id;
  onSelect: (id: Id) => void;
};

/** One of a few things to narrow a page by, in its head: a button that says which, and its menu. */
export function Choice<Id extends string>({ label, options, selected, onSelect }: ChoiceProps<Id>) {
  return (
    <Menu
      trigger={
        <Button>
          <span className="visually-hidden">{`${label}: `}</span>
          {options.find(({ id }) => id === selected)?.label}
          <Icon name="chevron-down" size="sm" />
        </Button>
      }
      items={options}
      selectedKey={selected}
      onSelectionChange={(picked) => {
        const option = options.find(({ id }) => id === picked);
        if (option !== undefined) onSelect(option.id);
      }}
    />
  );
}
