import type { ReactNode } from "react";

export interface EmptyStateProps {
  /** What isn't there, as a sentence: "Nothing needs you." */
  title: string;
  /** What to do next, or why it will fill: a line of text, or a button. */
  children?: ReactNode;
}

/** A list or a screen with nothing in it, saying so and what comes next, never left blank. */
export function EmptyState({ title, children }: EmptyStateProps) {
  return (
    <div className="empty-state">
      <p className="empty-state-title">{title}</p>
      {children !== undefined && <div className="empty-state-next">{children}</div>}
    </div>
  );
}
