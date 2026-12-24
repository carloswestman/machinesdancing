/** The instance picker, in the header: nothing at all unless the host has two or more instances. Plain text, as the other header controls are. An other instance with something waiting for you shows its count, and the picker a mark. */
export function Picker({ names, current, choose, pending = {} }: { names: string[]; current: string; choose: (name: string) => void; pending?: Record<string, number> }) {
  if (names.length < 2) return null;
  const marked = names.some((n) => n !== current && (pending[n] ?? 0) > 0);
  return (
    <span className="inline-flex items-center gap-1">
      {marked && <span aria-hidden="true" data-testid="picker-mark" className="text-human">●</span>}
      <select aria-label="Instance" className="rounded border border-line bg-transparent px-1 py-0.5 font-mono text-sm text-fg" value={current} onChange={(e) => choose(e.target.value)}>
        {names.map((n) => {
          const k = n === current ? 0 : (pending[n] ?? 0);
          return (
            <option key={n} value={n}>
              {k > 0 ? `${n} (${k})` : n}
            </option>
          );
        })}
      </select>
    </span>
  );
}
