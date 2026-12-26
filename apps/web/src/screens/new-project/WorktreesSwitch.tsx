import { Switch, type SwitchProps } from "@bazhen/web-ui/Switch.tsx";

/** Whether each task of a project gets a git worktree, last in the forms that make and edit one. */
export const WorktreesSwitch = (
  props: Pick<SwitchProps, "isSelected" | "isDisabled" | "onChange">,
) => (
  <div className="start-agent-group">
    <Switch
      label="Git worktree for each task"
      help="Each task works in its own copy of the code."
      {...props}
    />
  </div>
);
