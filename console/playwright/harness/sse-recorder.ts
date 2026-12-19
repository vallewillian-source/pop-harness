export type RecordedOrgEvent = {
    seq: number;
    kind: string;
    conversation_id: string | null;
    payload: Record<string, unknown>;
    created_at: number | null;
};

export interface SseRecorderOptions {
    baseUrl: string;
    orgId: string;
    token: string;
    lastEventId?: number | null;
    after?: number | null;
    onEvent?: (event: RecordedOrgEvent) => void;
}

type EventMatcher = (event: RecordedOrgEvent) => boolean;

type Waiter = {
    matches: EventMatcher;
    resolve: (event: RecordedOrgEvent) => void;
    reject: (error: Error) => void;
    timer: ReturnType<typeof setTimeout>;
};

type AbsenceWatcher = {
    matches: EventMatcher;
    reject: (error: Error) => void;
    timer: ReturnType<typeof setTimeout>;
};

type NoEventOptions = {
    sinceSeq?: number;
};

type StartOptions = {
    lastEventId?: number | null;
    after?: number | null;
};

const TERMINAL_STATUSES = new Set([400, 401, 403, 404, 405]);
const RECONNECT_DELAY_MS = 150;

function isRecord(value: unknown): value is Record<string, unknown> {
    return typeof value === "object" && value !== null && !Array.isArray(value);
}

function parseFrame(frame: string): RecordedOrgEvent | null {
    let id = "";
    let eventKind = "message";
    const dataLines: string[] = [];
    for (const rawLine of frame.split("\n")) {
        if (rawLine === "" || rawLine.startsWith(":")) {
            continue;
        }
        const separator = rawLine.indexOf(":");
        const field = separator === -1 ? rawLine : rawLine.slice(0, separator);
        let value = separator === -1 ? "" : rawLine.slice(separator + 1);
        if (value.startsWith(" ")) {
            value = value.slice(1);
        }
        if (field === "id") {
            id = value;
        } else if (field === "event") {
            eventKind = value;
        } else if (field === "data") {
            dataLines.push(value);
        }
    }
    if (dataLines.length === 0) {
        return null;
    }
    let data: Record<string, unknown> = {};
    try {
        const parsed: unknown = JSON.parse(dataLines.join("\n"));
        if (isRecord(parsed)) {
            data = parsed;
        }
    } catch {
        return null;
    }
    const parsedId = id.trim() === "" ? null : Number(id.trim());
    const seqValue = data.seq;
    const seq =
        typeof seqValue === "number" && Number.isFinite(seqValue)
            ? seqValue
            : parsedId !== null && Number.isFinite(parsedId)
              ? parsedId
              : null;
    if (seq === null) {
        return null;
    }
    const kind =
        typeof data.kind === "string" && data.kind !== ""
            ? data.kind
            : eventKind === "message"
              ? ""
              : eventKind;
    if (kind === "") {
        return null;
    }
    const conversationId =
        typeof data.conversation_id === "string" && data.conversation_id !== ""
            ? data.conversation_id
            : null;
    const payload = isRecord(data.payload) ? data.payload : {};
    const createdAt = typeof data.created_at === "number" ? data.created_at : null;
    return {
        seq,
        kind,
        conversation_id: conversationId,
        payload,
        created_at: createdAt,
    };
}

function describeEvent(event: RecordedOrgEvent): string {
    return `seq=${event.seq} kind=${event.kind} conversation=${event.conversation_id ?? "-"}`;
}

function wait(ms: number): Promise<void> {
    return new Promise((resolve) => {
        setTimeout(resolve, ms);
    });
}

export class SseRecorder {
    readonly events: RecordedOrgEvent[] = [];
    private readonly baseUrl: string;
    private readonly orgId: string;
    private readonly token: string;
    private readonly after: number | null;
    private readonly onEvent: ((event: RecordedOrgEvent) => void) | undefined;
    private cursor: number | null;
    private abortController: AbortController | null = null;
    private loopPromise: Promise<void> | null = null;
    private waiters = new Set<Waiter>();
    private absenceWatchers = new Set<AbsenceWatcher>();
    private started = false;
    private stopped = false;
    private connected = false;
    private failure: Error | null = null;

    constructor(options: SseRecorderOptions) {
        this.baseUrl = options.baseUrl.replace(/\/+$/, "");
        this.orgId = options.orgId;
        this.token = options.token;
        this.cursor = options.lastEventId ?? null;
        this.after = options.after ?? null;
        this.onEvent = options.onEvent;
    }

    get lastEventId(): number | null {
        return this.cursor;
    }

    get isConnected(): boolean {
        return this.connected;
    }

    get error(): Error | null {
        return this.failure;
    }

    mark(): number | null {
        return this.cursor;
    }

    eventsSince(seq: number): RecordedOrgEvent[] {
        return this.events.filter((event) => event.seq > seq);
    }

    eventsOfKind(kind: string): RecordedOrgEvent[] {
        return this.events.filter((event) => event.kind === kind);
    }

    async start(options: StartOptions = {}): Promise<this> {
        if (options.lastEventId !== undefined) {
            this.cursor = options.lastEventId;
        }
        if (typeof options.after === "number" && Number.isFinite(options.after)) {
            this.cursor = Math.max(this.cursor ?? 0, options.after);
        }
        if (this.started) {
            return this;
        }
        this.stopped = false;
        this.failure = null;
        this.started = true;
        const controller = new AbortController();
        this.abortController = controller;
        const response = await this.open(controller);
        this.connected = true;
        this.loopPromise = this.consume(response, controller);
        return this;
    }

    async stop(): Promise<void> {
        if (!this.started) {
            return;
        }
        this.stopped = true;
        this.started = false;
        this.connected = false;
        this.abortController?.abort();
        this.abortController = null;
        const loop = this.loopPromise;
        this.loopPromise = null;
        this.rejectPending(new Error("SSE recorder stopped"));
        if (loop !== null) {
            await loop.catch(() => undefined);
        }
    }

    waitFor(
        kind: string | readonly string[] | EventMatcher,
        predicateOrTimeout?: EventMatcher | number,
        timeoutMs = 5_000,
    ): Promise<RecordedOrgEvent> {
        let kinds: string | readonly string[] | null = null;
        let predicate: EventMatcher = () => true;
        let timeout = 5_000;
        if (typeof kind === "function") {
            predicate = kind;
            timeout = typeof predicateOrTimeout === "number" ? predicateOrTimeout : timeoutMs;
        } else {
            kinds = kind;
            if (typeof predicateOrTimeout === "function") {
                predicate = predicateOrTimeout;
                timeout = timeoutMs;
            } else if (typeof predicateOrTimeout === "number") {
                timeout = predicateOrTimeout;
            }
        }
        const matches: EventMatcher = (event) => {
            if (kinds !== null) {
                if (typeof kinds === "string") {
                    if (event.kind !== kinds) {
                        return false;
                    }
                } else if (!kinds.includes(event.kind)) {
                    return false;
                }
            }
            try {
                return predicate(event);
            } catch {
                return false;
            }
        };
        const existing = this.events.find(matches);
        if (existing !== undefined) {
            return Promise.resolve(existing);
        }
        if (this.stopped && !this.started) {
            return Promise.reject(new Error("SSE recorder is stopped"));
        }
        return new Promise<RecordedOrgEvent>((resolve, reject) => {
            const waiter: Waiter = {
                matches,
                resolve,
                reject,
                timer: setTimeout(() => {
                    this.waiters.delete(waiter);
                    const seen =
                        this.events.length === 0
                            ? "none"
                            : this.events
                                  .slice(-8)
                                  .map((event) => `${event.seq}:${event.kind}`)
                                  .join(",");
                    reject(
                        new Error(
                            `timed out after ${timeout}ms waiting for org event; captured=${seen}`,
                        ),
                    );
                }, timeout),
            };
            this.waiters.add(waiter);
        });
    }

    async noEvent(
        predicate: EventMatcher,
        windowMs = 500,
        options: NoEventOptions = {},
    ): Promise<void> {
        const sinceSeq = options.sinceSeq ?? this.cursor ?? -1;
        const matches: EventMatcher = (event) => {
            if (event.seq <= sinceSeq) {
                return false;
            }
            return predicate(event);
        };
        const existing = this.events.find(matches);
        if (existing !== undefined) {
            throw new Error(`unexpected org event ${describeEvent(existing)}`);
        }
        await new Promise<void>((resolve, reject) => {
            const watcher: AbsenceWatcher = {
                matches,
                reject,
                timer: setTimeout(() => {
                    this.absenceWatchers.delete(watcher);
                    resolve();
                }, windowMs),
            };
            this.absenceWatchers.add(watcher);
        });
    }

    private endpoint(): string {
        return `${this.baseUrl}/admin/v1/orgs/${encodeURIComponent(this.orgId)}/events`;
    }

    private async open(controller: AbortController): Promise<Response> {
        const url = new URL(this.endpoint());
        if (this.after !== null) {
            url.searchParams.set("after", String(this.after));
        }
        const headers: Record<string, string> = {
            accept: "text/event-stream",
            authorization: `Bearer ${this.token}`,
        };
        if (this.cursor !== null) {
            headers["last-event-id"] = String(this.cursor);
        }
        const response = await fetch(url, {
            method: "GET",
            headers,
            signal: controller.signal,
        });
        if (!response.ok) {
            const body = await response.text().catch(() => "");
            const error = new Error(
                `events stream answered HTTP ${response.status}${body === "" ? "" : `: ${body.slice(0, 300)}`}`,
            );
            this.failure = error;
            if (TERMINAL_STATUSES.has(response.status)) {
                this.stopped = true;
            }
            throw error;
        }
        return response;
    }

    private async consume(response: Response, controller: AbortController): Promise<void> {
        let current: Response | null = response;
        while (!controller.signal.aborted && !this.stopped) {
            let active: Response | null = current;
            current = null;
            if (active === null) {
                try {
                    await wait(RECONNECT_DELAY_MS);
                    if (controller.signal.aborted || this.stopped) {
                        return;
                    }
                    active = await this.open(controller);
                    this.connected = true;
                } catch (error) {
                    if (controller.signal.aborted || this.stopped) {
                        return;
                    }
                    if (error instanceof Error) {
                        this.failure = error;
                    }
                    await wait(RECONNECT_DELAY_MS);
                    continue;
                }
            }
            const body = active.body;
            if (body === null) {
                this.connected = false;
                continue;
            }
            const reader = body.getReader();
            const decoder = new TextDecoder();
            let pending = "";
            try {
                for (;;) {
                    const { done, value } = await reader.read();
                    if (done) {
                        break;
                    }
                    if (value !== undefined) {
                        pending += decoder.decode(value, { stream: true }).replace(/\r\n?/g, "\n");
                    }
                    let boundary = pending.indexOf("\n\n");
                    while (boundary !== -1) {
                        const frame = pending.slice(0, boundary);
                        pending = pending.slice(boundary + 2);
                        this.deliver(frame);
                        boundary = pending.indexOf("\n\n");
                    }
                }
                pending += decoder.decode().replace(/\r\n?/g, "\n");
                if (pending.trim() !== "") {
                    this.deliver(pending);
                }
            } catch (error) {
                if (!controller.signal.aborted && !this.stopped) {
                    this.failure = error instanceof Error ? error : new Error(String(error));
                }
            } finally {
                reader.releaseLock();
                this.connected = false;
            }
        }
    }

    private deliver(frame: string): void {
        const event = parseFrame(frame);
        if (event === null) {
            return;
        }
        this.cursor = this.cursor === null ? event.seq : Math.max(this.cursor, event.seq);
        this.events.push(event);
        for (const waiter of [...this.waiters]) {
            let hit = false;
            try {
                hit = waiter.matches(event);
            } catch {
                hit = false;
            }
            if (!hit) {
                continue;
            }
            clearTimeout(waiter.timer);
            this.waiters.delete(waiter);
            waiter.resolve(event);
        }
        for (const watcher of [...this.absenceWatchers]) {
            let hit = false;
            try {
                hit = watcher.matches(event);
            } catch {
                hit = false;
            }
            if (!hit) {
                continue;
            }
            clearTimeout(watcher.timer);
            this.absenceWatchers.delete(watcher);
            watcher.reject(new Error(`unexpected org event ${describeEvent(event)}`));
        }
        this.onEvent?.(event);
    }

    private rejectPending(error: Error): void {
        for (const waiter of [...this.waiters]) {
            clearTimeout(waiter.timer);
            this.waiters.delete(waiter);
            waiter.reject(error);
        }
        for (const watcher of [...this.absenceWatchers]) {
            clearTimeout(watcher.timer);
            this.absenceWatchers.delete(watcher);
            watcher.reject(error);
        }
    }
}

export async function startSseRecorder(options: SseRecorderOptions): Promise<SseRecorder> {
    const recorder = new SseRecorder(options);
    await recorder.start();
    return recorder;
}
