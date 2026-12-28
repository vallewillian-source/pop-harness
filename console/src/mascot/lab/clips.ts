import type { Clip } from "../clip";
import idle from "../clips/idle";
import moments from "../clips/moments";
import reading from "../clips/reading";
import searching from "../clips/searching";
import thinking from "../clips/thinking";
import writing from "../clips/writing";

export const PILOT: readonly Clip[] = [...idle, ...thinking, ...writing, ...searching, ...reading, ...moments];

export function clipById(id: string): Clip {
    const clip = PILOT.find((entry) => entry.id === id);
    if (clip === undefined) throw new Error(`unknown clip ${id}`);
    return clip;
}
