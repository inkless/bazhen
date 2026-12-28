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
          size={width}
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

export const OverARegion = () => {
  const [height, setHeight] = useState(100);
  return (
    <div style={{ display: "flex", flexDirection: "column", blockSize: 220 }}>
      <p style={{ flex: 1 }}>What gives way.</p>
      <section
        style={{
          position: "relative",
          boxSizing: "border-box",
          blockSize: height,
          paddingBlock: "var(--space-16)",
          borderBlockStart: "var(--stroke-hairline) solid var(--color-border)",
        }}
      >
        <ResizeEdge
          label="Height of the region"
          side="top"
          size={height}
          least={60}
          most={160}
          onResize={setHeight}
          onReset={() => setHeight(100)}
        />
        <p>What is resized.</p>
      </section>
    </div>
  );
};

export const AfterARegion = () => {
  const [width, setWidth] = useState(240);
  return (
    <div style={{ display: "flex", blockSize: 160 }}>
      <section
        style={{
          position: "relative",
          boxSizing: "border-box",
          inlineSize: width,
          paddingInline: "var(--space-16)",
          borderInlineEnd: "var(--stroke-hairline) solid var(--color-border)",
        }}
      >
        <ResizeEdge
          label="Width of the region"
          side="end"
          size={width}
          least={160}
          most={320}
          onResize={setWidth}
          onReset={() => setWidth(240)}
        />
        <p>What is resized.</p>
      </section>
      <p style={{ flex: 1, paddingInline: "var(--space-16)" }}>What gives way.</p>
    </div>
  );
};
