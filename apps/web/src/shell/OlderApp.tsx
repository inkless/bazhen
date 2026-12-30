import { Button, IconButton } from "@bazhen/web-ui/Button.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { useState } from "react";
import { useAppVersion, useHost } from "../host/hooks.ts";
import type { ThisBazhen } from "../subjects/updates.ts";
import { versionWord } from "./new-version-words.ts";
import { isOlder, releasePage } from "./older-app-words.ts";

/** Which version's line the person closed in this app. */
const CLOSED = "bazhen.olderAppClosed";

/**
 * The quiet line, in the desktop app alone, that there is a newer version of the app: the one of the
 * Bazhen that runs, which is updated apart from it. Closed, it stays so until a newer Bazhen runs.
 */
export function OlderAppLine({ runs }: { readonly runs: ThisBazhen }) {
  const host = useHost();
  const app = useAppVersion();
  const [closed, setClosed] = useState(() => host.storage.read(CLOSED));
  const { version, checkout } = runs;
  if (app === null || checkout || version === closed || !isOlder(app, version)) return null;
  const close = () => {
    host.storage.write(CLOSED, version);
    setClosed(version);
  };
  return (
    <div className="bz-shell-banner">
      <Icon name="info" size="sm" />
      <span className="bz-shell-banner-said">There&apos;s a newer version of the desktop app.</span>
      <Button size="sm" preventFocusOnPress onPress={() => host.openExternal(releasePage(version))}>
        Get {versionWord(version)}
      </Button>
      <IconButton size="sm" icon="x" aria-label="Close" preventFocusOnPress onPress={close} />
    </div>
  );
}
