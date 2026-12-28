import { useEffect, useRef, useState } from "react";
import { STATES, type MascotState } from "../clip";
import { ClipLibrary } from "../clips";
import { idleAlive } from "../clips/idle";
import { mountMascot } from "../engine";
import { Mascot } from "../Mascot";

export type SoloState = MascotState | "none" | "calm";

function Calm({ size }: { size: number }) {
    const stage = useRef<SVGSVGElement | null>(null);
    useEffect(() => {
        const only = () => Promise.resolve({ default: [idleAlive] });
        const library = new ClipLibrary(
            Object.fromEntries(STATES.map((state) => [state, only])) as ConstructorParameters<typeof ClipLibrary>[0],
        );
        if (stage.current !== null) {
            void mountMascot(stage.current, { size, state: "idle", library }).then((handle) => handle.run(true));
        }
    }, [size]);
    return (
        <span className="mascot">
            <svg ref={stage} width={size} height={size} />
        </span>
    );
}

export function Solo({ size, state }: { size: number; state: SoloState }) {
    const [current, setCurrent] = useState(state);
    useEffect(() => {
        window.mascotState = setCurrent;
    }, []);
    if (current === "calm") return <div style={{ padding: 80 }}><Calm size={size} /></div>;
    return <div style={{ padding: 80 }}>{current === "none" ? null : <Mascot size={size} state={current} />}</div>;
}
