#!/usr/bin/env node
// Stub: the size count (docs/design/development.md §13.8) is not written yet.

export function productionLines(_numstat: string): number {
  throw new Error("not implemented");
}

export function inlineTestsStart(_text: string): number | undefined {
  throw new Error("not implemented");
}

export function inlineTestLines(_diff: string, _oldStart: number | undefined, _newStart: number | undefined): number {
  throw new Error("not implemented");
}
