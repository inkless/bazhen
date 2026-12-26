import { useState } from "react";
import { ResizeEdge } from "./ResizeEdge.tsx";
import type { StoryMeta } from "./story-kit.tsx";

export default { title: "ResizeEdge", component: ResizeEdge } satisfies StoryMeta;

export const BesideARegion = () => {
  const [width, setWidth] = useState(240);
  return (
    <div style={{ display: "flex", blockSize: 160 }}>
      <p style={{ flex: 1 }}>What gives way.</p>
      <section
        style={{
          position: "relative",
          boxSizing: "border-box",
          inlineSize: width,
          paddingInline: "var(--space-16)",
          borderInlineStart: "var(--stroke-hairline) solid var(--color-border)",
        }}
      >
        <ResizeEdge
          label="Width of the region"
          width={width}
          least={160}
          most={320}
          onResize={setWidth}
          onReset={() => setWidth(240)}
        />
        <p>What is resized.</p>
      </section>
    </div>
  );
};
