// Credits outside contributors in a release's notes (technical design §12.1,
// #2293). Stubs for the red `test:` commit; the next commit implements them.

export type Person = { login: string; bot?: boolean };

export type Pull = { number: number; author: Person; coauthors: Person[] };

export function outside(_person: Person): boolean {
  throw new Error("not implemented");
}

export function entryRange(_entry: string): { repo: string; owner: string; name: string; from: string } | undefined {
  throw new Error("not implemented");
}

export function credit(_entry: string, _input: { repo: string; pulls: Pull[]; first: Set<string> }): string {
  throw new Error("not implemented");
}

export function firstTimers(_input: {
  pulls: Pull[];
  merged: Map<string, number[]>;
  emails: Map<string, string[]>;
  earlier: Set<string>;
}): Set<string> {
  throw new Error("not implemented");
}

export function addresses(_log: string): Set<string> {
  throw new Error("not implemented");
}
