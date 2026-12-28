import "./remote-tag.css";

/** Says that an agent, or what a launcher starts, works on another computer. */
export const RemoteTag = ({ id }: { id?: string }) => (
  <span className="remote-tag" id={id}>
    remote
  </span>
);
