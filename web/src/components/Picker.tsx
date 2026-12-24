/** The instance picker, in the header: nothing at all unless the host has two or more instances. Plain text, as the other header controls are. */
export function Picker({ names, current, choose }: { names: string[]; current: string; choose: (name: string) => void }) {
  if (names.length < 2) return null;
  return (
    <select aria-label="Instance" className="rounded border border-line bg-transparent px-1 py-0.5 font-mono text-sm text-fg" value={current} onChange={(e) => choose(e.target.value)}>
      {names.map((n) => (
        <option key={n} value={n}>
          {n}
        </option>
      ))}
    </select>
  );
}
