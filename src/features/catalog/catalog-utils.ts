export function errorMessage(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === "string") return error;
  return "Something went wrong.";
}

export function shortHash(hash: string | null | undefined, length = 7): string {
  if (!hash) return "—";
  return hash.length > length ? hash.slice(0, length) : hash;
}

export function setWith<T>(set: ReadonlySet<T>, value: T, present: boolean): Set<T> {
  const next = new Set(set);
  if (present) next.add(value);
  else next.delete(value);
  return next;
}

export function setMany<T>(set: ReadonlySet<T>, values: Iterable<T>, present: boolean): Set<T> {
  const next = new Set(set);
  for (const value of values) {
    if (present) next.add(value);
    else next.delete(value);
  }
  return next;
}
