import "./mark.css";

/** The mockup's mark: a square of squares, its centre open and one lit. */
export function Mark() {
  return (
    <span aria-hidden="true" className="bz-shell-mark">
      {Array.from({ length: 9 }, (_, i) => (
        <span key={i} />
      ))}
    </span>
  );
}
