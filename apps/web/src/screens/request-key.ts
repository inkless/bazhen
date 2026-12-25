import { useRef } from "react";

/** Gives a request's key: the same for one asked again as it was, until its outcome is known. */
export function useKeyOf(newKey: () => string) {
  const unsettled = useRef<{ asked: string; key: string } | null>(null);
  return {
    keyOf: (request: object) => {
      const asked = JSON.stringify(request);
      const key = unsettled.current?.asked === asked ? unsettled.current.key : newKey();
      unsettled.current = { asked, key };
      return key;
    },
    settle: () => {
      unsettled.current = null;
    },
  };
}
