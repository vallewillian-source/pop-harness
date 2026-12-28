import type { Clip } from "../clip";
import approval from "../clips/approval";
import company from "../clips/company";
import done from "../clips/done";
import idle from "../clips/idle";
import listening from "../clips/listening";
import patience from "../clips/patience";
import reading from "../clips/reading";
import searching from "../clips/searching";
import sleep from "../clips/sleep";
import thinking from "../clips/thinking";
import trouble from "../clips/trouble";
import using from "../clips/using";
import writing from "../clips/writing";

export const CLIPS: readonly Clip[] = [
    ...idle,
    ...listening,
    ...thinking,
    ...patience,
    ...writing,
    ...searching,
    ...reading,
    ...using,
    ...approval,
    ...done,
    ...trouble,
    ...company,
    ...sleep,
];

export function clipById(id: string): Clip {
    const clip = CLIPS.find((entry) => entry.id === id);
    if (clip === undefined) throw new Error(`unknown clip ${id}`);
    return clip;
}
