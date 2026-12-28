import { Addressed } from "../../shell/Addressed.tsx";
import { type AskedBlock, askedOf } from "./asked-text.ts";

/** What a block says, an item at a time. */
const wordsOf = (block: AskedBlock) => (block.kind === "text" ? [block.text] : block.items);

/**
 * What an agent asks in its own words: its first line as the card's title, and what follows as
 * normal text with paragraphs and simple lists. Nothing else in it is markup, but its addresses are
 * links. `isCut` says that it is only the start.
 */
export function AskedText({ text, isCut }: { text: string; isCut: boolean }) {
  const { title, blocks } = askedOf(text);
  return (
    <>
      {title !== null && (
        <h2 className="need-summary">
          <Addressed text={title} isCut={isCut && blocks.length === 0} />
        </h2>
      )}
      {blocks.length > 0 && (
        <div className="need-text">
          {blocks.map((block, at) => (
            // The parts of one text never change places, and have no id of their own.
            <Block key={at} block={block} isCut={isCut && at === blocks.length - 1} />
          ))}
        </div>
      )}
    </>
  );
}

function Block({ block, isCut }: { block: AskedBlock; isCut: boolean }) {
  const words = wordsOf(block);
  const said = words.map((text, at) => (
    <Addressed key={at} text={text} isCut={isCut && at === words.length - 1} />
  ));
  if (block.kind === "text") return <p>{said}</p>;
  const items = said.map((item, at) => <li key={at}>{item}</li>);
  return block.kind === "bullets" ? <ul>{items}</ul> : <ol start={block.from}>{items}</ol>;
}
