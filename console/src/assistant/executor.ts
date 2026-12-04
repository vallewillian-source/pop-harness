import { translate } from "../i18n";
import {
    type Affordance,
    type AffordanceRegistry,
    type PauseController,
} from "./registry";
import {
    allowedRoutes,
    diffSnapshots,
    snapshotFor,
    type SnapshotScreen,
} from "./snapshot";

export type ExecutorAction =
    | { type: "focus"; id: string }
    | { type: "fill"; id: string; value: string }
    | { type: "select"; id: string; value: string }
    | { type: "toggle"; id: string; value: boolean | "on" | "off" }
    | { type: "click"; id: string }
    | { type: "navigate"; route: string }
    | { type: "scroll"; direction: "up" | "down" }
    | { type: "highlight"; id: string; tip?: string }
    | { type: "wait_for"; screen: string };

export type ExecutorOutcome = "ok" | "unavailable" | "stale" | "refused" | "timeout" | "paused";

export type TrayCandidate = {
    affordanceId: string;
    summary: string;
    diff: string;
    risk: "R1" | "R2" | "R3";
    destructive: boolean;
};

export type ExecutorResult = {
    outcome: ExecutorOutcome;
    failedAt?: number;
    snapshotDiff: string;
    trayCandidate?: TrayCandidate;
};

export type ExecutorOptions = {
    screen: SnapshotScreen | (() => SnapshotScreen);
    pause?: PauseController;
    navigate?: (route: string) => void | Promise<void>;
    currentRoute?: () => string | undefined;
    waitFor?: (screen: string) => boolean | Promise<boolean>;
    scroll?: (direction: "up" | "down") => void | Promise<void>;
    highlight?: (element: HTMLElement, tip: string) => void;
    shortTextLimit?: number;
    waitForTimeoutMs?: number;
};

type ActionStatus = "ok" | "unavailable" | "stale" | "refused" | "timeout" | "commit";

const DEFAULT_SHORT_TEXT_LIMIT = 24;
const DEFAULT_WAIT_TIMEOUT_MS = 10_000;

function setNativeValue(
    element: HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement,
    value: string,
): void {
    const prototype =
        typeof HTMLTextAreaElement !== "undefined" && element instanceof HTMLTextAreaElement
            ? HTMLTextAreaElement.prototype
            : typeof HTMLSelectElement !== "undefined" && element instanceof HTMLSelectElement
              ? HTMLSelectElement.prototype
              : HTMLInputElement.prototype;
    const setter = Object.getOwnPropertyDescriptor(prototype, "value")?.set;
    if (setter) setter.call(element, value);
    else element.value = value;
}

function dispatch(element: Element, type: string): void {
    element.dispatchEvent(new Event(type, { bubbles: true }));
}

function asBoolean(value: boolean | "on" | "off"): boolean {
    return value === true || value === "on";
}

function delay(ms: number): Promise<void> {
    return new Promise((resolve) => {
        setTimeout(resolve, ms);
    });
}

export class ActionExecutor {
    private lastFocused: Affordance | null = null;
    private ringed: HTMLElement | null = null;

    constructor(
        private readonly registry: AffordanceRegistry,
        private readonly options: ExecutorOptions,
    ) {}

    async run(actions: ExecutorAction[]): Promise<ExecutorResult> {
        const before = this.snapshot();
        let trayCandidate: TrayCandidate | undefined;

        const stop = (outcome: ExecutorOutcome, failedAt: number): ExecutorResult => {
            this.restoreFocus();
            return {
                outcome,
                failedAt,
                snapshotDiff: diffSnapshots(before, this.snapshot()),
                ...(trayCandidate ? { trayCandidate } : {}),
            };
        };

        for (let index = 0; index < actions.length; index += 1) {
            if (this.options.pause?.paused) return stop("paused", index);
            const action = actions[index]!;
            const status = await this.perform(action);
            if (status === "commit") {
                trayCandidate = this.candidate(action, before);
                return stop("ok", index);
            }
            if (status !== "ok") return stop(status, index);
        }

        return {
            outcome: "ok",
            snapshotDiff: diffSnapshots(before, this.snapshot()),
        };
    }

    private currentScreen(): SnapshotScreen {
        return typeof this.options.screen === "function"
            ? this.options.screen()
            : this.options.screen;
    }

    private snapshot(): string {
        return snapshotFor(this.currentScreen(), this.registry);
    }

    private restoreFocus(): void {
        const element = this.lastFocused?.element;
        if (element && element.isConnected) element.focus();
    }

    private resolve(id: string): { affordance?: Affordance; status?: ActionStatus } {
        const affordance = this.registry.get(id);
        if (!affordance) return { status: "unavailable" };
        const element = affordance.element;
        if (element && !element.isConnected) return { status: "stale" };
        return { affordance };
    }

    private ring(element: HTMLElement | null | undefined): void {
        if (!element) return;
        if (this.ringed && this.ringed !== element) {
            this.ringed.classList.remove("poph-assistant-ring");
        }
        element.classList.add("poph-assistant-ring");
        this.ringed = element;
    }

    private async perform(action: ExecutorAction): Promise<ActionStatus> {
        switch (action.type) {
            case "focus":
                return this.focus(action.id);
            case "fill":
                return this.fill(action.id, action.value);
            case "select":
                return this.select(action.id, action.value);
            case "toggle":
                return this.toggle(action.id, action.value);
            case "click":
                return this.click(action.id);
            case "navigate":
                return this.navigate(action.route);
            case "scroll":
                return this.scroll(action.direction);
            case "highlight":
                return this.highlight(action.id, action.tip);
            case "wait_for":
                return this.waitFor(action.screen);
        }
    }

    private async focus(id: string): Promise<ActionStatus> {
        const { affordance, status } = this.resolve(id);
        if (!affordance) return status ?? "unavailable";
        const element = affordance.element;
        if (element) element.focus();
        affordance.onFocus?.();
        this.ring(element);
        this.lastFocused = affordance;
        return "ok";
    }

    private async fill(id: string, value: string): Promise<ActionStatus> {
        const { affordance, status } = this.resolve(id);
        if (!affordance) return status ?? "unavailable";
        if (affordance.kind !== "text" && affordance.kind !== "number") return "unavailable";
        const element = affordance.element;
        const limit = this.options.shortTextLimit ?? DEFAULT_SHORT_TEXT_LIMIT;
        if (element && (element instanceof HTMLInputElement || element instanceof HTMLTextAreaElement)) {
            if (value.length <= limit) {
                let typed = "";
                for (const character of value) {
                    typed += character;
                    setNativeValue(element, typed);
                    dispatch(element, "input");
                }
                if (value.length === 0) dispatch(element, "input");
            } else {
                setNativeValue(element, value);
                dispatch(element, "input");
            }
            dispatch(element, "change");
        } else {
            await affordance.onChange?.(value);
        }
        this.registry.update(id, { value });
        this.registry.markChanged(id);
        this.ring(element);
        this.lastFocused = affordance;
        return "ok";
    }

    private async select(id: string, value: string): Promise<ActionStatus> {
        const { affordance, status } = this.resolve(id);
        if (!affordance) return status ?? "unavailable";
        if (affordance.kind !== "select") return "unavailable";
        if (affordance.options && !affordance.options.includes(value)) return "unavailable";
        const element = affordance.element;
        if (element && element instanceof HTMLSelectElement) {
            setNativeValue(element, value);
            dispatch(element, "change");
        } else {
            await affordance.onChange?.(value);
        }
        this.registry.update(id, { value });
        this.registry.markChanged(id);
        this.ring(element);
        this.lastFocused = affordance;
        return "ok";
    }

    private async toggle(id: string, value: boolean | "on" | "off"): Promise<ActionStatus> {
        const { affordance, status } = this.resolve(id);
        if (!affordance) return status ?? "unavailable";
        if (affordance.kind !== "toggle") return "unavailable";
        const next = asBoolean(value);
        const element = affordance.element;
        if (element && element instanceof HTMLInputElement) {
            element.checked = next;
            dispatch(element, "change");
        } else {
            await affordance.onChange?.(next);
        }
        this.registry.update(id, { value: next });
        this.registry.markChanged(id);
        this.ring(element);
        this.lastFocused = affordance;
        return "ok";
    }

    private async click(id: string): Promise<ActionStatus> {
        const { affordance, status } = this.resolve(id);
        if (!affordance) return status ?? "unavailable";
        if (affordance.kind === "commit") return "commit";
        if (affordance.kind !== "button" && affordance.kind !== "tab") return "unavailable";
        if (affordance.kind === "tab") {
            for (const sibling of this.registry.all()) {
                if (sibling.kind === "tab" && sibling.id !== id && sibling.active) {
                    this.registry.update(sibling.id, { active: false });
                }
            }
            this.registry.update(id, { active: true });
        }
        const element = affordance.element;
        if (affordance.onClick) await affordance.onClick();
        else if (element) element.click();
        this.ring(element);
        this.lastFocused = affordance;
        return "ok";
    }

    private async navigate(route: string): Promise<ActionStatus> {
        if (!allowedRoutes(this.currentScreen().level).includes(route)) return "refused";
        if (!this.options.navigate) return "unavailable";
        await this.options.navigate(route);
        return "ok";
    }

    private async scroll(direction: "up" | "down"): Promise<ActionStatus> {
        if (this.options.scroll) {
            await this.options.scroll(direction);
            return "ok";
        }
        if (typeof document === "undefined") return "ok";
        const area = document.querySelector<HTMLElement>(".poph-app__main");
        if (!area) return "ok";
        const amount = direction === "down" ? 320 : -320;
        if (typeof area.scrollBy === "function") area.scrollBy({ top: amount, behavior: "smooth" });
        else area.scrollTop += amount;
        return "ok";
    }

    private async highlight(id: string, tip?: string): Promise<ActionStatus> {
        const { affordance, status } = this.resolve(id);
        if (!affordance) return status ?? "unavailable";
        const element = affordance.element;
        const text = tip && tip.length > 0 ? tip : translate("assistant.actingTip");
        if (element) {
            element.classList.add("poph-assistant-ring");
            element.classList.add("poph-assistant-highlight");
            element.setAttribute("data-assistant-tip", text);
        }
        if (element && this.options.highlight) this.options.highlight(element, text);
        return "ok";
    }

    private async waitFor(screen: string): Promise<ActionStatus> {
        const current = this.options.currentRoute?.();
        if (current === screen) return "ok";
        if (this.options.waitFor) {
            const ready = await this.options.waitFor(screen);
            return ready ? "ok" : "timeout";
        }
        if (!this.options.currentRoute) return "ok";
        const timeout = this.options.waitForTimeoutMs ?? DEFAULT_WAIT_TIMEOUT_MS;
        const started = Date.now();
        while (Date.now() - started < timeout) {
            if (this.options.currentRoute() === screen) return "ok";
            await delay(50);
        }
        return "timeout";
    }

    private candidate(action: ExecutorAction, before: string): TrayCandidate {
        const affordance = "id" in action ? this.registry.get(action.id) : undefined;
        return {
            affordanceId: affordance?.id ?? "",
            summary: affordance?.summary ?? affordance?.label ?? "",
            diff: diffSnapshots(before, this.snapshot()),
            risk: affordance?.commit?.risk ?? "R1",
            destructive: affordance?.commit?.destructive ?? false,
        };
    }
}
