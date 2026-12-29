import { useCallback, useEffect, useId, useRef, useState, type CSSProperties, type PointerEvent } from "react";
import type { Cue, MascotState, MascotTopic } from "./clip";
import type { MascotHandle } from "./engine";
import { featureScale, viewBoxFor } from "./figure";
import { AMBER_BASE, AMBER_TOP, INK, REST_BODY } from "./geometry";
import { STILL_LIMIT } from "./limits";
import { claimLive, releaseLive, type LiveSeat } from "./live";
import { MascotIcon } from "./MascotIcon";
import "./mascot.css";

export type MascotMoment = { readonly state: MascotState; readonly id: number; readonly cue?: Cue };

export type MascotProps = {
    state?: MascotState;
    topic?: MascotTopic | null;
    cues?: readonly Cue[];
    moment?: MascotMoment | null;
    greet?: boolean;
    playful?: boolean;
    size?: number;
    active?: boolean;
    label?: string;
    className?: string;
    area?: string;
};

const NO_CUES: readonly Cue[] = [];
const FOLLOW_MS = 900;
const STIR_GAP_MS = 1500;
const STIRS = ["pointermove", "pointerdown", "keydown", "wheel"] as const;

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

function StageFigure({ size, hidden }: { size: number; hidden: boolean }) {
    const paint = `mascot-figure-${useId()}`;
    const scale = featureScale(size);
    return (
        <svg
            width={size}
            height={size}
            viewBox={viewBoxFor(size)}
            focusable="false"
            style={hidden ? { visibility: "hidden" } : undefined}
        >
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

function LiveMascot({
    state = "idle",
    topic = null,
    cues = NO_CUES,
    moment = null,
    greet = false,
    playful = false,
    size = 40,
    active = true,
    area,
}: MascotProps) {
    const root = useRef<HTMLSpanElement | null>(null);
    const stage = useRef<HTMLCanvasElement | null>(null);
    const handle = useRef<MascotHandle | null>(null);
    const latest = useRef({ state, topic, cues });
    const played = useRef(moment?.id ?? null);
    const follow = useRef(0);
    const reduced = useReducedMotion();
    const [visible, setVisible] = useState(false);
    const [live, setLive] = useState(false);
    const [mounted, setMounted] = useState(false);
    const [arriving, setArriving] = useState(greet && active && !reduced);
    const greeting = useRef(arriving);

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
        latest.current = { state, topic, cues };
        handle.current?.cues(cues);
        handle.current?.topic(topic);
        handle.current?.request(state);
    }, [state, topic, cues]);

    useEffect(() => {
        if (moment === null || moment.id === played.current) return;
        played.current = moment.id;
        handle.current?.request(moment.state, moment.cue);
    }, [moment]);

    useEffect(() => {
        const canvas = stage.current;
        if (!live || canvas === null) return;
        let dropped = false;
        void import("./engine")
            .then(async ({ mountMascot, warmMascot }) => {
                const created = await mountMascot(canvas, {
                    size,
                    state: latest.current.state,
                    topic: latest.current.topic,
                    greet: greeting.current,
                    reduced,
                });
                if (dropped) {
                    created.destroy();
                    return;
                }
                greeting.current = false;
                handle.current = created;
                created.cues(latest.current.cues);
                created.topic(latest.current.topic);
                created.request(latest.current.state);
                created.run(true);
                setMounted(true);
                if (!reduced) void warmMascot();
            })
            .catch(() => undefined)
            .finally(() => {
                if (!dropped) setArriving(false);
            });
        return () => {
            dropped = true;
            window.clearTimeout(follow.current);
            handle.current?.destroy();
            handle.current = null;
            setMounted(false);
        };
    }, [live, reduced, size]);

    useEffect(() => {
        const scope = area === undefined ? null : root.current?.closest(area);
        if (!mounted || scope === null || scope === undefined) return;
        let last = -Infinity;
        const stir = () => {
            const now = performance.now();
            if (now - last < STIR_GAP_MS) return;
            last = now;
            handle.current?.stir();
        };
        for (const name of STIRS) scope.addEventListener(name, stir, { passive: true });
        return () => {
            for (const name of STIRS) scope.removeEventListener(name, stir);
        };
    }, [mounted, area]);

    const aim = useCallback((event: PointerEvent<HTMLSpanElement>) => {
        const box = event.currentTarget.getBoundingClientRect();
        const reach = Math.max(1, box.width / 2);
        return {
            x: (event.clientX - box.left - reach) / reach,
            y: (event.clientY - box.top - reach) / reach,
        };
    }, []);

    const watch = (event: PointerEvent<HTMLSpanElement>) => {
        window.clearTimeout(follow.current);
        handle.current?.look(aim(event));
    };
    const release = () => {
        window.clearTimeout(follow.current);
        follow.current = window.setTimeout(() => handle.current?.look(null), FOLLOW_MS);
    };
    const play = playful
        ? {
              onPointerEnter: (event: PointerEvent<HTMLSpanElement>) => {
                  if (event.pointerType === "touch") return;
                  watch(event);
                  handle.current?.request("noticed");
              },
              onPointerMove: watch,
              onPointerLeave: release,
              onPointerDown: (event: PointerEvent<HTMLSpanElement>) => {
                  handle.current?.press(aim(event).x);
                  if (event.pointerType === "touch") release();
              },
          }
        : {};

    return (
        <span ref={root} className="mascot-seat" style={{ "--mascot-size": `${size}px` } as CSSProperties} {...play}>
            {!mounted && <StageFigure size={size} hidden={arriving} />}
            <canvas ref={stage} className="mascot-stage" hidden={!mounted} />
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
