import type { CSSProperties, Ref } from "react";

export function Seat({ stage, size }: { stage: Ref<HTMLCanvasElement>; size: number }) {
    return (
        <span className="mascot">
            <span className="mascot-seat" style={{ "--mascot-size": `${size}px` } as CSSProperties}>
                <canvas ref={stage} className="mascot-stage" />
            </span>
        </span>
    );
}
