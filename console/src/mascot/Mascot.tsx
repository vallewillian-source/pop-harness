import { useEffect, useId, useRef, useState } from "react";
import type { MascotState } from "./clip";
import type { MascotHandle } from "./engine";
import { featureScale, viewBoxFor } from "./figure";
import { AMBER_BASE, AMBER_TOP, INK, REST_BODY } from "./geometry";
import { STILL_LIMIT } from "./limits";
import { claimLive, releaseLive, type LiveSeat } from "./live";
import { MascotIcon } from "./MascotIcon";
import "./mascot.css";

export type MascotProps = {
    state?: MascotState;
    size?: number;
    active?: boolean;
    label?: string;
    className?: string;
};

function prefersStill(): boolean {
    return typeof window.matchMedia === "function" && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

function useReducedMotion(): boolean {
    const [reduced, setReduced] = useState(prefersStill);
    useEffect(() => {
        if (typeof window.matchMedia !== "function") return;
        const query = window.matchMedia("(prefers-reduced-motion: reduce)");
        const update = () => setReduced(query.matches);
        update();
        query.addEventListener("change", update);
        return () => query.removeEventListener("change", update);
    }, []);
    return reduced;
}

function StageFigure({ size }: { size: number }) {
    const paint = useId();
    const scale = featureScale(size);
    return (
        <svg width={size} height={size} viewBox={viewBoxFor(size)} focusable="false">
            <defs>
                <linearGradient id={paint} gradientUnits="userSpaceOnUse" x1="0" y1="-80" x2="0" y2="93">
                    <stop offset="0" stopColor={AMBER_TOP} />
                    <stop offset="1" stopColor={AMBER_BASE} />
                </linearGradient>
            </defs>
            <path d={REST_BODY} fill={`url(#${paint})`} />
            <circle cx="-34" cy="-14" r={9.5 * scale} fill={INK} />
            <circle cx="34" cy="-14" r={9.5 * scale} fill={INK} />
            <path
                d="M-30 16C-18 40 18 40 30 16C18 40 -18 40 -30 16Z"
                fill={INK}
                stroke={INK}
                strokeWidth={10 * scale}
                strokeLinecap="round"
                strokeLinejoin="round"
            />
        </svg>
    );
}

function LiveMascot({ state = "idle", size = 40, active = true }: MascotProps) {
    const root = useRef<HTMLSpanElement | null>(null);
    const stage = useRef<SVGSVGElement | null>(null);
    const handle = useRef<MascotHandle | null>(null);
    const latest = useRef(state);
    const [visible, setVisible] = useState(false);
    const [live, setLive] = useState(false);
    const [mounted, setMounted] = useState(false);
    const reduced = useReducedMotion();

    useEffect(() => {
        const node = root.current;
        if (node === null) return;
        if (typeof IntersectionObserver === "undefined") {
            setVisible(true);
            return;
        }
        const observer = new IntersectionObserver((entries) => {
            const entry = entries[entries.length - 1];
            if (entry !== undefined) setVisible(entry.isIntersecting);
        });
        observer.observe(node);
        return () => observer.disconnect();
    }, []);

    const wants = visible && active;
    useEffect(() => {
        if (!wants) return;
        const seat: LiveSeat = { grant: setLive };
        claimLive(seat);
        return () => {
            releaseLive(seat);
            setLive(false);
        };
    }, [wants]);

    useEffect(() => {
        latest.current = state;
        handle.current?.request(state);
    }, [state]);

    useEffect(() => {
        const svg = stage.current;
        if (!live || svg === null) return;
        let dropped = false;
        void import("./engine")
            .then(({ mountMascot }) => mountMascot(svg, { size, state: latest.current, reduced }))
            .then((created) => {
                if (dropped) {
                    created.destroy();
                    return;
                }
                handle.current = created;
                created.request(latest.current);
                created.run(true);
                setMounted(true);
            })
            .catch(() => undefined);
        return () => {
            dropped = true;
            handle.current?.destroy();
            handle.current = null;
            setMounted(false);
        };
    }, [live, reduced, size]);

    return (
        <span ref={root}>
            {!mounted && <StageFigure size={size} />}
            <svg ref={stage} width={size} height={size} focusable="false" style={mounted ? undefined : { display: "none" }} />
        </span>
    );
}

export function Mascot({ label, className, ...props }: MascotProps) {
    const size = props.size ?? 40;
    return (
        <span
            className={className === undefined ? "mascot" : `mascot ${className}`}
            {...(label === undefined ? { "aria-hidden": true } : { role: "img", "aria-label": label })}
        >
            {size <= STILL_LIMIT ? <MascotIcon size={size} /> : <LiveMascot {...props} size={size} />}
        </span>
    );
}
