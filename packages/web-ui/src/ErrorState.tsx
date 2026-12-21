import { Button } from "./Button.tsx";

export interface ErrorStateProps {
  /** What failed, in plain words. */
  message: string;
  /** Tries again; left out when trying again can't help, and then no Retry is offered. */
  onRetry?: () => void;
}

/** Something that couldn't be shown: what failed, and Retry when it could help. */
export function ErrorState({ message, onRetry }: ErrorStateProps) {
  return (
    <div className="error-state" role="alert">
      <p className="error-state-message">{message}</p>
      {onRetry !== undefined && <Button onPress={onRetry}>Retry</Button>}
    </div>
  );
}
