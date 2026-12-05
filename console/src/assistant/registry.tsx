import {
    createContext,
    useCallback,
    useContext,
    useEffect,
    useMemo,
    useRef,
    useSyncExternalStore,
    type ReactNode,
} from "react";

export type AffordanceKind =
    | "text"
    | "select"
    | "toggle"
    | "number"
    | "tab"
    | "button"
    | "list"
    | "commit";

export type AffordanceRisk = "R1" | "R2" | "R3";

export type AffordanceCommit = {
    risk: AffordanceRisk;
    destructive: boolean;
    onCommit?: () => void | Promise<void>;
};

export type Affordance = {
    id: string;
    kind: AffordanceKind;
    label: string;
    value?: string | number | boolean;
    options?: string[];
    enabled?: boolean;
    visible?: boolean;
    active?: boolean;
    dirty?: boolean;
    total?: number;
    items?: string[];
    element?: HTMLElement | null;
    commit?: AffordanceCommit;
    summary?: string;
    onFocus?: () => void;
    onChange?: (value: string | number | boolean) => void | Promise<void>;
    onClick?: () => void | Promise<void>;
};

export type AffordanceSpec = Affordance;

function isDevelopment(): boolean {
    if (import.meta.env.DEV !== undefined) return import.meta.env.DEV;
    const runtime = (globalThis as { process?: { env?: { NODE_ENV?: string } } }).process;
    return runtime?.env?.NODE_ENV !== "production";
}

function normalize(affordance: Affordance): Affordance {
    return {
        ...affordance,
        options: affordance.options ? [...affordance.options] : undefined,
        items: affordance.items ? [...affordance.items] : undefined,
    };
}

function sameArray(left?: string[], right?: string[]): boolean {
    if (left === right) return true;
    if (!left || !right) return false;
    return left.length === right.length && left.every((value, index) => value === right[index]);
}

function sameCommit(left?: AffordanceCommit, right?: AffordanceCommit): boolean {
    if (left === right) return true;
    if (!left || !right) return false;
    return (
        left.risk === right.risk &&
        left.destructive === right.destructive &&
        left.onCommit === right.onCommit
    );
}

function sameAffordance(left: Affordance, right: Affordance): boolean {
    return (
        left.id === right.id &&
        left.kind === right.kind &&
        left.label === right.label &&
        Object.is(left.value, right.value) &&
        sameArray(left.options, right.options) &&
        left.enabled === right.enabled &&
        left.visible === right.visible &&
        left.active === right.active &&
        left.dirty === right.dirty &&
        left.total === right.total &&
        sameArray(left.items, right.items) &&
        left.element === right.element &&
        sameCommit(left.commit, right.commit) &&
        left.summary === right.summary &&
        left.onFocus === right.onFocus &&
        left.onChange === right.onChange &&
        left.onClick === right.onClick
    );
}

export class AffordanceRegistry {
    private readonly entries = new Map<string, Affordance>();
    private readonly owners = new Map<string, symbol>();
    private readonly listeners = new Set<() => void>();
    private readonly changed = new Set<string>();

    register(affordance: Affordance, owner: symbol = Symbol("affordance")): void {
        const current = this.owners.get(affordance.id);
        if (current && current !== owner && isDevelopment()) {
            throw new Error(`Duplicate affordance id "${affordance.id}"`);
        }
        this.entries.set(affordance.id, normalize(affordance));
        this.owners.set(affordance.id, owner);
        this.emit();
    }

    update(id: string, patch: Partial<Affordance>): void {
        const current = this.entries.get(id);
        if (!current) return;
        const next = normalize({ ...current, ...patch, id });
        if (sameAffordance(current, next)) return;
        this.entries.set(id, next);
        this.emit();
    }

    setElement(id: string, element: HTMLElement | null): void {
        this.update(id, { element });
    }

    unregister(id: string, owner?: symbol): void {
        const current = this.owners.get(id);
        if (owner && current !== owner) return;
        this.entries.delete(id);
        this.owners.delete(id);
        this.changed.delete(id);
        this.emit();
    }

    get(id: string): Affordance | undefined {
        return this.entries.get(id);
    }

    has(id: string): boolean {
        return this.entries.has(id);
    }

    all(): Affordance[] {
        return [...this.entries.values()];
    }

    get size(): number {
        return this.entries.size;
    }

    clear(): void {
        this.entries.clear();
        this.owners.clear();
        this.changed.clear();
        this.emit();
    }

    isChanged(id: string): boolean {
        return this.changed.has(id);
    }

    markChanged(id: string): void {
        const affordance = this.entries.get(id);
        if (!affordance) return;
        this.changed.add(id);
        const element = affordance.element;
        if (element) {
            element.classList.add("poph-assistant-change");
            element.setAttribute("data-assistant-changed", "true");
        }
        this.emit();
    }

    resetChanges(): void {
        for (const id of this.changed) {
            const element = this.entries.get(id)?.element;
            if (!element) continue;
            element.classList.remove("poph-assistant-change");
            element.removeAttribute("data-assistant-changed");
        }
        this.changed.clear();
        this.emit();
    }

    subscribe(listener: () => void): () => void {
        this.listeners.add(listener);
        return () => {
            this.listeners.delete(listener);
        };
    }

    private emit(): void {
        this.listeners.forEach((listener) => listener());
    }
}

export class PauseController {
    private value = false;
    private readonly listeners = new Set<() => void>();

    get paused(): boolean {
        return this.value;
    }

    set(value: boolean): void {
        if (this.value === value) return;
        this.value = value;
        this.listeners.forEach((listener) => listener());
    }

    pause(): void {
        this.set(true);
    }

    resume(): void {
        this.set(false);
    }

    subscribe = (listener: () => void): (() => void) => {
        this.listeners.add(listener);
        return () => {
            this.listeners.delete(listener);
        };
    };

    getSnapshot = (): boolean => this.value;
}

type AssistantContextValue = {
    registry: AffordanceRegistry;
    pause: PauseController;
};

const AssistantContext = createContext<AssistantContextValue | null>(null);

export function AffordanceProvider({
    children,
    registry,
    pause,
}: {
    children: ReactNode;
    registry?: AffordanceRegistry;
    pause?: PauseController;
}): ReactNode {
    const created = useRef<AssistantContextValue | null>(null);
    if (!created.current) {
        created.current = {
            registry: new AffordanceRegistry(),
            pause: new PauseController(),
        };
    }
    const value = useMemo<AssistantContextValue>(
        () => ({
            registry: registry ?? created.current!.registry,
            pause: pause ?? created.current!.pause,
        }),
        [registry, pause],
    );

    useEffect(() => {
        if (typeof document === "undefined") return;
        const handleInput = (): void => value.pause.pause();
        document.addEventListener("keydown", handleInput);
        document.addEventListener("pointerdown", handleInput);
        return () => {
            document.removeEventListener("keydown", handleInput);
            document.removeEventListener("pointerdown", handleInput);
        };
    }, [value.pause]);

    return <AssistantContext.Provider value={value}>{children}</AssistantContext.Provider>;
}

function useAssistantContext(): AssistantContextValue {
    const value = useContext(AssistantContext);
    if (!value) {
        throw new Error("useAffordance must be used inside AffordanceProvider");
    }
    return value;
}

export function useAffordanceRegistry(): AffordanceRegistry {
    return useAssistantContext().registry;
}

export type AssistantPause = {
    paused: boolean;
    setPaused: (value: boolean) => void;
    pause: () => void;
    resume: () => void;
};

export function useAssistantPaused(): AssistantPause {
    const { pause } = useAssistantContext();
    const paused = useSyncExternalStore(pause.subscribe, pause.getSnapshot, pause.getSnapshot);
    return useMemo<AssistantPause>(
        () => ({
            paused,
            setPaused: (value: boolean) => pause.set(value),
            pause: () => pause.pause(),
            resume: () => pause.resume(),
        }),
        [pause, paused],
    );
}

export function useAffordance(spec: AffordanceSpec): (node: HTMLElement | null) => void {
    const context = useContext(AssistantContext);
    const registry = context?.registry;
    const token = useRef(Symbol(spec.id)).current;
    const element = useRef<HTMLElement | null>(spec.element ?? null);
    const current = useRef(spec);
    current.current = spec;

    useEffect(() => {
        if (!registry) return;
        registry.register(
            { ...current.current, element: element.current ?? current.current.element ?? null },
            token,
        );
        return () => {
            registry.unregister(spec.id, token);
        };
    }, [registry, spec.id, token]);

    useEffect(() => {
        if (!registry) return;
        registry.update(spec.id, {
            ...current.current,
            element: element.current ?? current.current.element ?? null,
        });
    });

    return useCallback(
        (node: HTMLElement | null) => {
            element.current = node;
            if (!registry) return;
            registry.setElement(current.current.id, node);
        },
        [registry],
    );
}
