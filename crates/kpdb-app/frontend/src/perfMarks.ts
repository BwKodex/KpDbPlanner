// Named timestamps for the open path, read by the `KPDB_SMOKE=perf`
// measurement (canvas/smokePerf.ts). Cheap enough to leave on: one
// `performance.now()` per mark, and only the first mark of a name is kept.
const marks = new Map<string, number>();

export function mark(name: string): void {
  if (!marks.has(name)) marks.set(name, performance.now());
}

export function resetMarks(): void {
  marks.clear();
}

export function markTime(name: string): number | undefined {
  return marks.get(name);
}
