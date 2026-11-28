export const MAX_UI_ROWS = 0;
export interface Oversized {
  line: number;
  rows: number;
}
export function oversizedOutlines(_feature: string): Oversized[] {
  throw new Error("not implemented");
}
