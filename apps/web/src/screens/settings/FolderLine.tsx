import { useLayoutEffect, useRef } from "react";

/** `folder`, then without more and more of its start, as the end says which it is. */
function shorter(folder: string): readonly string[] {
  const parts = folder.split("/");
  return [folder, ...parts.slice(2).map((_, at) => `…/${parts.slice(at + 2).join("/")}`)];
}

/** A folder on one line. One too long for it loses whole folders off its start. */
export function FolderLine({ folder }: { folder: string }) {
  const line = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const element = line.current;
    if (element === null) return undefined;
    const fit = () => {
      // The last one tried is left where none fits, and its end is cut by the style.
      shorter(folder).some((text) => {
        element.textContent = text;
        return element.scrollWidth <= element.clientWidth;
      });
    };
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(element);
    return () => observer.disconnect();
  }, [folder]);
  return <span ref={line} className="project-order-folder project-order-path" title={folder} />;
}
