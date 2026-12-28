import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { STATES, type Clip, type MascotState } from "../clip";
import { MascotClock, type ClockClient } from "../clock";
import { mountMascot, type MascotHandle } from "../engine";
import { MascotIcon } from "../MascotIcon";
import { Player } from "../player";
import { Rig } from "../rig";
import { PILOT } from "./clips";
import { SwapMeter } from "./meter";
import { CONVERSATION, CONVERSATION_MS, type Line } from "./script";
import "../mascot.css";
import "./lab.css";

type Theme = "dark" | "light";

const SIZES = [24, 32, 40, 64, 160] as const;
const SPEEDS = [0.25, 0.5, 0.75, 1] as const;

function useClient(clock: MascotClock, client: ClockClient): void {
    useEffect(() => {
        clock.add(client);
        return () => clock.remove(client);
    }, [client, clock]);
}

function ClipView({ clip, size, clock }: { clip: Clip; size: number; clock: MascotClock }) {
    const stage = useRef<SVGSVGElement | null>(null);
    useEffect(() => {
        const svg = stage.current;
        if (svg === null) return;
        const player = new Player(new Rig(svg, size));
        let rest = 0;
        const start = () => {
            rest = 0;
            player.play(clip);
            player.finish();
        };
        start();
        const client: ClockClient = {
            advance: (elapsed) => {
                const need = player.advance(elapsed);
                if (!player.ended) return need;
                rest += elapsed;
                if (rest < 900) return Math.min(need, 900 - rest);
                start();
                return 0;
            },
        };
        const observer = new IntersectionObserver((entries) => {
            if (entries[entries.length - 1]?.isIntersecting === true) clock.add(client);
            else clock.remove(client);
        });
        observer.observe(svg);
        return () => {
            observer.disconnect();
            clock.remove(client);
            player.destroy();
        };
    }, [clip, clock, size]);
    return (
        <span className="mascot">
            <svg ref={stage} width={size} height={size} />
        </span>
    );
}

function Directed({
    state,
    size,
    clock,
    onSwap,
}: {
    state: MascotState;
    size: number;
    clock: MascotClock;
    onSwap?: (clip: Clip) => void;
}) {
    const stage = useRef<SVGSVGElement | null>(null);
    const handle = useRef<MascotHandle | null>(null);
    const latest = useRef(state);
    const swap = useRef(onSwap);
    swap.current = onSwap;
    useEffect(() => {
        latest.current = state;
        handle.current?.request(state);
    }, [state]);
    useEffect(() => {
        const svg = stage.current;
        if (svg === null) return;
        let dropped = false;
        void mountMascot(svg, { size, state: latest.current, clock, onSwap: (clip) => swap.current?.(clip) }).then((made) => {
            if (dropped) {
                made.destroy();
                return;
            }
            handle.current = made;
            made.request(latest.current);
            made.run(true);
        });
        return () => {
            dropped = true;
            handle.current?.destroy();
            handle.current = null;
        };
    }, [clock, size]);
    return (
        <span className="mascot">
            <svg ref={stage} width={size} height={size} />
        </span>
    );
}

function Choice<T extends string | number>({
    label,
    value,
    options,
    show,
    onChange,
}: {
    label: string;
    value: T;
    options: readonly T[];
    show?: (option: T) => string;
    onChange: (option: T) => void;
}) {
    return (
        <fieldset className="lab-choice">
            <legend>{label}</legend>
            {options.map((option) => (
                <button key={option} type="button" aria-pressed={option === value} onClick={() => onChange(option)}>
                    {show === undefined ? option : show(option)}
                </button>
            ))}
        </fieldset>
    );
}

function Meter({ meter }: { meter: SwapMeter }) {
    useSyncExternalStore(meter.subscribe, meter.snapshot);
    const [, refresh] = useState(0);
    useEffect(() => {
        const timer = window.setInterval(() => refresh((count) => count + 1), 250);
        return () => window.clearInterval(timer);
    }, []);
    return (
        <dl className="lab-meter">
            <div>
                <dt>Swaps in the last second</dt>
                <dd>{meter.lastSecond()}</dd>
            </div>
            <div>
                <dt>Most in any second</dt>
                <dd>{meter.worst}</dd>
            </div>
            <div>
                <dt>Shortest gap</dt>
                <dd>{meter.shortest === Infinity ? "none yet" : `${Math.round(meter.shortest)} ms`}</dd>
            </div>
            <div>
                <dt>Total swaps</dt>
                <dd>{meter.total}</dd>
            </div>
        </dl>
    );
}

type Scene = { state: MascotState; lines: Line[]; tray: boolean; streamed: number; streaming: string };
const EMPTY: Scene = { state: "idle", lines: [], tray: false, streamed: 0, streaming: "" };

function useConversation(clock: MascotClock, playing: boolean): Scene {
    const [scene, setScene] = useState<Scene>(EMPTY);
    const client = useMemo<ClockClient>(() => {
        let now = 0;
        let next = 0;
        let stream: { text: string; over: number; from: number; line: number } | null = null;
        let current = EMPTY;
        return {
            advance: (elapsed) => {
                now += elapsed;
                if (now >= CONVERSATION_MS) {
                    now = 0;
                    next = 0;
                    stream = null;
                    current = EMPTY;
                }
                let changed = false;
                while (CONVERSATION[next] !== undefined && (CONVERSATION[next]?.at ?? Infinity) <= now) {
                    const cue = CONVERSATION[next] as (typeof CONVERSATION)[number];
                    next += 1;
                    changed = true;
                    const lines = cue.line === undefined ? current.lines : [...current.lines, cue.line];
                    if (cue.stream !== undefined) stream = { ...cue.stream, from: now, line: lines.length - 1 };
                    current = { ...current, state: cue.state ?? current.state, lines, tray: cue.tray ?? current.tray };
                }
                if (stream !== null) {
                    const { text, over, from, line } = stream;
                    const count = Math.min(text.length, Math.floor(((now - from) / over) * text.length));
                    current = {
                        ...current,
                        lines: current.lines.map((entry, index) =>
                            index === line ? { ...entry, text: text.slice(0, count) } : entry,
                        ),
                    };
                    changed = true;
                    if (count === text.length) stream = null;
                }
                if (changed) setScene(current);
                return stream !== null ? 80 : Math.max(1, (CONVERSATION[next]?.at ?? CONVERSATION_MS) - now);
            },
        };
    }, []);
    useEffect(() => {
        if (!playing) return;
        clock.add(client);
        return () => clock.remove(client);
    }, [client, clock, playing]);
    return scene;
}

function ChatPanel({ theme, scene, size, children }: { theme: Theme; scene: Scene; size: number; children: ReactNode }) {
    return (
        <section className="lab-panel" data-theme={theme}>
            <header>
                {children}
                <span>
                    <strong>POP Bot</strong>
                    <small>{scene.state}</small>
                </span>
            </header>
            <div className="lab-thread">
                {scene.lines.slice(-6).map((line, index) => (
                    <p key={`${scene.lines.length}-${index}`} className={`lab-line lab-line--${line.from}`}>
                        {line.from === "bot" && <MascotIcon size={Math.min(20, size)} />}
                        <span>{line.text}</span>
                    </p>
                ))}
            </div>
            <footer className={scene.tray ? "lab-tray lab-tray--on" : "lab-tray"}>
                <span>1 change waiting for approval</span>
                <b>Approve</b>
            </footer>
        </section>
    );
}

const NOOP: ClockClient = { advance: () => Infinity };

export function Lab() {
    const clock = useMemo(() => new MascotClock(), []);
    useClient(clock, NOOP);
    const [state, setState] = useState<MascotState>("idle");
    const [size, setSize] = useState<number>(64);
    const [speed, setSpeed] = useState<number>(1);
    const [themes, setThemes] = useState<"dark" | "light" | "both">("both");
    const [playing, setPlaying] = useState(true);
    const [current, setCurrent] = useState("");
    const stageMeter = useMemo(() => new SwapMeter(), []);
    const chatMeter = useMemo(() => new SwapMeter(), []);
    const scene = useConversation(clock, playing);
    clock.speed = speed;

    const onStageSwap = useCallback(
        (clip: Clip) => {
            stageMeter.mark();
            setCurrent(clip.id);
        },
        [stageMeter],
    );
    const visible: Theme[] = themes === "both" ? ["dark", "light"] : [themes];

    return (
        <main className="lab">
            <header className="lab-top">
                <h1>POP Bot mascot lab</h1>
                <Choice label="Speed" value={speed} options={SPEEDS} show={(option) => `${option}x`} onChange={setSpeed} />
                <Choice label="Clip size" value={size} options={SIZES} show={(option) => `${option} px`} onChange={setSize} />
                <Choice label="Theme" value={themes} options={["both", "dark", "light"] as const} onChange={setThemes} />
            </header>

            <section className="lab-block">
                <h2>Director</h2>
                <Choice label="State" value={state} options={STATES} onChange={setState} />
                <p className="lab-now">
                    Playing <code>{current}</code>
                </p>
                <Meter meter={stageMeter} />
                <div className="lab-sizes">
                    {visible.map((theme) => (
                        <div key={theme} className="lab-surface" data-theme={theme}>
                            {[160, 64, 40, 32].map((pixels) => (
                                <figure key={pixels}>
                                    <Directed
                                        state={state}
                                        size={pixels}
                                        clock={clock}
                                        onSwap={theme === visible[0] && pixels === 160 ? onStageSwap : undefined}
                                    />
                                    <figcaption>{pixels}</figcaption>
                                </figure>
                            ))}
                            {[24, 20, 16].map((pixels) => (
                                <figure key={pixels}>
                                    <MascotIcon size={pixels} />
                                    <figcaption>{pixels}</figcaption>
                                </figure>
                            ))}
                        </div>
                    ))}
                </div>
            </section>

            <section className="lab-block">
                <h2>Conversation</h2>
                <button type="button" className="lab-play" onClick={() => setPlaying((value) => !value)}>
                    {playing ? "Pause" : "Play"}
                </button>
                <Meter meter={chatMeter} />
                <div className="lab-panels">
                    {visible.map((theme) => (
                        <ChatPanel key={theme} theme={theme} scene={scene} size={40}>
                            <Directed
                                state={scene.state}
                                size={48}
                                clock={clock}
                                onSwap={theme === visible[0] ? chatMeter.mark : undefined}
                            />
                        </ChatPanel>
                    ))}
                </div>
            </section>

            <section className="lab-block">
                <h2>Clips</h2>
                {visible.map((theme) => (
                    <div key={theme} className="lab-grid" data-theme={theme}>
                        {PILOT.map((clip) => (
                            <figure key={clip.id}>
                                {size <= 28 ? <MascotIcon size={size} /> : <ClipView clip={clip} size={size} clock={clock} />}
                                <figcaption>{clip.id}</figcaption>
                            </figure>
                        ))}
                    </div>
                ))}
            </section>
        </main>
    );
}
