import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { mascotLab as TEXT } from "../../i18n/pt-BR/mascotLab";
import { cuesAt } from "../almanac";
import { STATES, type Clip, type Cue, type MascotState } from "../clip";
import { createSheet, Painter } from "../canvas";
import { MascotClock, type ClockClient } from "../clock";
import { mountMascot, warmMascot, type MascotHandle } from "../engine";
import { MascotIcon } from "../MascotIcon";
import { Player } from "../player";
import { Rig } from "../rig";
import { createSeenStore } from "../seen";
import { CLIPS } from "./clips";
import { SwapMeter } from "./meter";
import { CONVERSATION, CONVERSATION_MS, type Line } from "./script";
import { Seat } from "./Seat";
import { toField, fromField, occasionsOf, simulate, type Simulation } from "./when";
import "../mascot.css";
import "./lab.css";

type Theme = "dark" | "light";
type Filter = MascotState | "all";

const CLIP_NAMES: Readonly<Record<string, string>> = TEXT.clipNames;
const FILTERS: readonly Filter[] = ["all", ...STATES];

const SIZES = [32, 40, 64, 96, 160] as const;
const SPEEDS = [0.25, 0.5, 0.75, 1] as const;
const LOCALES = ["pt-BR", "en"] as const;
const SIGNALS = ["none", "long", "risk", "spree"] as const;

type Signal = (typeof SIGNALS)[number];

const cueOf = (signal: Signal): Cue | null => (signal === "none" ? null : signal);

function useClient(clock: MascotClock, client: ClockClient): void {
    useEffect(() => {
        clock.add(client);
        return () => clock.remove(client);
    }, [client, clock]);
}

function ClipView({ clip, size, clock, take }: { clip: Clip; size: number; clock: MascotClock; take: number }) {
    const stage = useRef<HTMLCanvasElement | null>(null);
    const replay = useRef<() => void>(() => undefined);
    useEffect(() => {
        if (take > 0) replay.current();
    }, [take]);
    useEffect(() => {
        const canvas = stage.current;
        if (canvas === null) return;
        const sheet = createSheet();
        const player = new Player(new Rig(sheet, size));
        const painter = new Painter(canvas, sheet, size, () => painter.paint());
        let rest = 0;
        const start = () => {
            rest = 0;
            player.play(clip);
            player.finish();
        };
        start();
        let shown = false;
        const client: ClockClient = {
            advance: (elapsed) => {
                const need = player.advance(elapsed);
                painter.paint();
                if (!player.ended) return need;
                rest += elapsed;
                if (rest < 900) return Math.min(need, 900 - rest);
                start();
                return 0;
            },
        };
        const observer = new IntersectionObserver((entries) => {
            shown = entries[entries.length - 1]?.isIntersecting === true;
            if (shown) clock.add(client);
            else clock.remove(client);
        });
        observer.observe(canvas);
        replay.current = () => {
            start();
            if (!shown) return;
            clock.remove(client);
            clock.add(client);
        };
        return () => {
            replay.current = () => undefined;
            observer.disconnect();
            clock.remove(client);
            player.destroy();
            painter.destroy();
        };
    }, [clip, clock, size]);
    return <Seat stage={stage} size={size} />;
}

function ClipCard({ clip, size, clock, round }: { clip: Clip; size: number; clock: MascotClock; round: number }) {
    const [take, setTake] = useState(0);
    return (
        <figure>
            <ClipView clip={clip} size={size} clock={clock} take={take + round} />
            <figcaption>
                <b>{CLIP_NAMES[clip.id] ?? clip.id}</b>
                <code>{clip.id}</code>
            </figcaption>
            <button type="button" onClick={() => setTake((count) => count + 1)}>
                {TEXT.replay}
            </button>
        </figure>
    );
}

function Directed({
    state,
    take = 0,
    size,
    clock,
    signal = "none",
    simulation = null,
    locale,
    onSwap,
}: {
    state: MascotState;
    take?: number;
    size: number;
    clock: MascotClock;
    signal?: Signal;
    simulation?: Simulation | null;
    locale?: string;
    onSwap?: (clip: Clip) => void;
}) {
    const stage = useRef<HTMLCanvasElement | null>(null);
    const handle = useRef<MascotHandle | null>(null);
    const latest = useRef({ state, signal });
    const swap = useRef(onSwap);
    swap.current = onSwap;
    useEffect(() => {
        latest.current = { state, signal };
        const cue = cueOf(signal);
        handle.current?.cues(cue === null ? [] : [cue]);
        handle.current?.request(state, cue);
    }, [signal, state, take]);
    useEffect(() => {
        const canvas = stage.current;
        if (canvas === null) return;
        let dropped = false;
        let dated = simulation === null;
        const seen = simulation === null ? undefined : createSeenStore({ storage: null, now: simulation.now });
        void mountMascot(canvas, {
            size,
            state: latest.current.state,
            clock,
            seen,
            now: simulation?.now,
            locale,
            random: () => Math.random() * (dated ? 1 : 0.39),
            onSwap: (clip) => {
                if (clip.cue !== null) dated = true;
                swap.current?.(clip);
            },
        }).then((made) => {
            if (dropped) {
                made.destroy();
                return;
            }
            handle.current = made;
            const cue = cueOf(latest.current.signal);
            made.cues(cue === null ? [] : [cue]);
            made.request(latest.current.state, cue);
            made.run(true);
        });
        return () => {
            dropped = true;
            handle.current?.destroy();
            handle.current = null;
        };
    }, [clock, locale, simulation, size]);
    return <Seat stage={stage} size={size} />;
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
                <dt>{TEXT.lastSecond}</dt>
                <dd>{meter.lastSecond()}</dd>
            </div>
            <div>
                <dt>{TEXT.worst}</dt>
                <dd>{meter.worst}</dd>
            </div>
            <div>
                <dt>{TEXT.shortest}</dt>
                <dd>{meter.shortest === Infinity ? TEXT.none : `${Math.floor(meter.shortest)} ms`}</dd>
            </div>
            <div>
                <dt>{TEXT.total}</dt>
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
                    <strong>{TEXT.assistant}</strong>
                    <small>{TEXT.stateNames[scene.state]}</small>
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
                <span>{TEXT.waiting}</span>
                <b>{TEXT.approve}</b>
            </footer>
        </section>
    );
}

function When({ simulation, locale, onChange, onLocale }: {
    simulation: Simulation | null;
    locale: (typeof LOCALES)[number];
    onChange: (simulation: Simulation | null) => void;
    onLocale: (locale: (typeof LOCALES)[number]) => void;
}) {
    const cues = cuesAt(simulation?.at ?? new Date(), locale);
    return (
        <div className="lab-when">
            <label>
                <span>{TEXT.when}</span>
                <input
                    type="datetime-local"
                    value={simulation === null ? "" : toField(simulation.at)}
                    onChange={(event) => onChange(simulate(fromField(event.target.value)))}
                />
            </label>
            <button type="button" aria-pressed={simulation === null} onClick={() => onChange(null)}>
                {TEXT.today}
            </button>
            {occasionsOf(new Date().getFullYear()).map(({ cue, at }) => (
                <button key={cue} type="button" aria-pressed={simulation?.at.getTime() === at.getTime()} onClick={() => onChange(simulate(at))}>
                    {TEXT.cueNames[cue]}
                </button>
            ))}
            <Choice label={TEXT.locale} value={locale} options={LOCALES} onChange={onLocale} />
            <p>
                {TEXT.active} <b>{cues.length === 0 ? TEXT.noCue : cues.map((cue) => TEXT.cueNames[cue]).join(", ")}</b>
            </p>
        </div>
    );
}

const NOOP: ClockClient = { advance: () => Infinity };

export function SoloClips({ clips, size }: { clips: readonly Clip[]; size: number }) {
    const clock = useMemo(() => new MascotClock(), []);
    return (
        <div className="lab-solo">
            {clips.map((clip) => (
                <ClipView key={clip.id} clip={clip} size={size} clock={clock} take={0} />
            ))}
        </div>
    );
}

export function Lab() {
    const clock = useMemo(() => new MascotClock(), []);
    useClient(clock, NOOP);
    useEffect(() => void warmMascot(), []);
    const [state, setState] = useState<MascotState>("idle");
    const [size, setSize] = useState<number>(96);
    const [speed, setSpeed] = useState<number>(1);
    const [themes, setThemes] = useState<"dark" | "light" | "both">("both");
    const [take, setTake] = useState(0);
    const [filter, setFilter] = useState<Filter>("all");
    const [round, setRound] = useState(0);
    const [playing, setPlaying] = useState(true);
    const [current, setCurrent] = useState("");
    const [signal, setSignal] = useState<Signal>("none");
    const [simulation, setSimulation] = useState<Simulation | null>(null);
    const [locale, setLocale] = useState<(typeof LOCALES)[number]>("pt-BR");
    const stageMeter = useMemo(() => new SwapMeter(), [simulation, locale]);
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
    const clips = CLIPS.filter((clip) => filter === "all" || clip.state === filter);
    const visible: Theme[] = themes === "both" ? ["dark", "light"] : [themes];

    return (
        <main className="lab">
            <header className="lab-top">
                <h1>{TEXT.title}</h1>
                <Choice label={TEXT.speed} value={speed} options={SPEEDS} show={(option) => `${option}x`} onChange={setSpeed} />
                <Choice label={TEXT.size} value={size} options={SIZES} show={(option) => `${option} px`} onChange={setSize} />
                <Choice
                    label={TEXT.theme}
                    value={themes}
                    options={["both", "dark", "light"] as const}
                    show={(option) => TEXT[option]}
                    onChange={setThemes}
                />
            </header>

            <section className="lab-block">
                <h2>{TEXT.states}</h2>
                <p className="lab-hint">{TEXT.statesHint}</p>
                <Choice
                    label={TEXT.state}
                    value={state}
                    options={STATES}
                    show={(option) => TEXT.stateNames[option]}
                    onChange={setState}
                />
                <Choice
                    label={TEXT.signal}
                    value={signal}
                    options={SIGNALS}
                    show={(option) => (option === "none" ? TEXT.noCue : TEXT.cueNames[option])}
                    onChange={setSignal}
                />
                <When simulation={simulation} locale={locale} onChange={setSimulation} onLocale={setLocale} />
                <p className="lab-hint">{TEXT.whenHint}</p>
                <p className="lab-now">
                    <button type="button" onClick={() => setTake((count) => count + 1)}>
                        {TEXT.again}
                    </button>
                    <span>
                        {TEXT.playing} <b>{CLIP_NAMES[current] ?? current}</b> <code>{current}</code>
                    </span>
                </p>
                <Meter meter={stageMeter} />
                <div className="lab-sizes">
                    {visible.map((theme) => (
                        <div key={theme} className="lab-surface" data-theme={theme}>
                            {[160, 64, 40, 32].map((pixels) => (
                                <figure key={pixels}>
                                    <Directed
                                        state={state}
                                        take={take}
                                        size={pixels}
                                        clock={clock}
                                        signal={signal}
                                        simulation={simulation}
                                        locale={locale}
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
                <h2>{TEXT.conversation}</h2>
                <button type="button" className="lab-play" onClick={() => setPlaying((value) => !value)}>
                    {playing ? TEXT.pause : TEXT.play}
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
                <h2>{TEXT.clips}</h2>
                <Choice
                    label={TEXT.filter}
                    value={filter}
                    options={FILTERS}
                    show={(option) => (option === "all" ? TEXT.all : TEXT.stateNames[option])}
                    onChange={setFilter}
                />
                <p className="lab-now">
                    <button type="button" onClick={() => setRound((count) => count + 1)}>
                        {TEXT.replayAll}
                    </button>
                    <span>{TEXT.count.replace("{count}", String(clips.length))}</span>
                </p>
                {visible.map((theme) => (
                    <div key={theme} className="lab-grid" data-theme={theme}>
                        {clips.map((clip) => (
                            <ClipCard key={clip.id} clip={clip} size={size} clock={clock} round={round} />
                        ))}
                    </div>
                ))}
            </section>
        </main>
    );
}
