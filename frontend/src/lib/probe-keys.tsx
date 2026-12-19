const items = ["a", "b", "c"];

export function A() {
  return <div>{items.map((item) => <span key={item}>{item}</span>)}</div>;
}

export function B() {
  const cells = ["healthy", "stale", "stalled", "no-heartbeat", "sleeping", "idle", "total"] as const;
  return <div>{cells.map((cell) => <span key={cell}>{cell}</span>)}</div>;
}

export function C({ rows }: { rows: number }) {
  return (
    <div>
      {Array.from({ length: rows }, (_, i) => `skeleton-${i + 1}`).map((id) => (
        <span key={id} />
      ))}
    </div>
  );
}

export function D({ rows }: { rows: number }) {
  return (
    <div>
      {Array.from({ length: rows }, (_, i) => i).map((n) => (
        <span key={n} />
      ))}
    </div>
  );
}
