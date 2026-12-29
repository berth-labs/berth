import { useCallback, useRef, useState } from "react";

/**
 * Tracks a set of item ids with an in-flight operation. The ref guards against
 * double clicks that land before React re-renders the disabled state.
 */
export function useKeyedBusy() {
  const [ids, setIds] = useState<Set<string>>(() => new Set());
  const ref = useRef<Set<string>>(new Set());

  const start = useCallback((id: string): boolean => {
    if (ref.current.has(id)) return false;
    const next = new Set(ref.current);
    next.add(id);
    ref.current = next;
    setIds(next);
    return true;
  }, []);

  const stop = useCallback((id: string) => {
    if (!ref.current.has(id)) return;
    const next = new Set(ref.current);
    next.delete(id);
    ref.current = next;
    setIds(next);
  }, []);

  const clear = useCallback(() => {
    if (ref.current.size === 0) return;
    const next = new Set<string>();
    ref.current = next;
    setIds(next);
  }, []);

  return { ids, start, stop, clear };
}
