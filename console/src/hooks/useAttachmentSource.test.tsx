import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setToken } from "../api/client";
import { FakeServer } from "../testing/server";
import {
    ATTACHMENT_CACHE_BYTES,
    ATTACHMENT_MAX_IN_FLIGHT,
    attachmentCacheBytes,
    clearAttachmentSources,
    useAttachmentSource,
} from "./useAttachmentSource";

function Probe({
    orgId = "org_1",
    conversationId = "conv_1",
    attachmentId = "att_1",
    enabled = true,
}: {
    orgId?: string;
    conversationId?: string;
    attachmentId?: string;
    enabled?: boolean;
}) {
    const source = useAttachmentSource({
        orgId,
        conversationId,
        attachmentId,
        enabled,
    });
    return (
        <div ref={source.targetRef} data-testid="target">
            <span data-testid="status">{source.status}</span>
            <span data-testid="url">{source.url ?? ""}</span>
            <button type="button" onClick={source.retry}>
                retry
            </button>
        </div>
    );
}

const createObjectURL = vi.fn();
const revokeObjectURL = vi.fn();
let objectUrlSequence = 0;

beforeEach(() => {
    objectUrlSequence = 0;
    createObjectURL.mockReset();
    createObjectURL.mockImplementation(() => `blob:attachment-${++objectUrlSequence}`);
    revokeObjectURL.mockReset();
    Object.defineProperty(URL, "createObjectURL", {
        configurable: true,
        writable: true,
        value: createObjectURL,
    });
    Object.defineProperty(URL, "revokeObjectURL", {
        configurable: true,
        writable: true,
        value: revokeObjectURL,
    });
    setToken("poph_test_token");
    clearAttachmentSources();
});

afterEach(() => {
    clearAttachmentSources();
    setToken(null);
    vi.unstubAllGlobals();
});

function attachmentServer() {
    return new FakeServer()
        .respond("GET", "/orgs/org_1/conversations/conv_1/attachments/att_1", {
            status: 200,
            text: "image-bytes",
            headers: { "content-type": "image/png" },
        })
        .respond("GET", "/orgs/org_2/conversations/conv_1/attachments/att_1", {
            status: 200,
            text: "image-bytes-two",
            headers: { "content-type": "image/png" },
        })
        .install();
}

class FakeIntersectionObserver {
    static instances: FakeIntersectionObserver[] = [];
    private readonly callback: IntersectionObserverCallback;
    private readonly targets: Element[] = [];
    disconnected = false;

    constructor(callback: IntersectionObserverCallback) {
        this.callback = callback;
        FakeIntersectionObserver.instances.push(this);
    }

    observe(target: Element): void {
        this.targets.push(target);
    }

    unobserve(): void {}

    disconnect(): void {
        this.disconnected = true;
    }

    trigger(isIntersecting = true): void {
        this.callback(
            this.targets.map((target) => ({ target, isIntersecting }) as IntersectionObserverEntry),
            this as unknown as IntersectionObserver,
        );
    }
}

describe("useAttachmentSource", () => {
    it("fetches only after the attachment is near the viewport", async () => {
        FakeIntersectionObserver.instances = [];
        vi.stubGlobal("IntersectionObserver", FakeIntersectionObserver);
        const server = attachmentServer();
        render(<Probe />);

        expect(server.callsFor("GET", "/attachments/att_1")).toHaveLength(0);
        expect(screen.getByTestId("status")).toHaveTextContent("idle");
        const observer = FakeIntersectionObserver.instances[0];
        expect(observer).toBeDefined();

        act(() => {
            observer?.trigger(true);
        });

        await waitFor(() => expect(screen.getByTestId("status")).toHaveTextContent("ready"));
        expect(server.callsFor("GET", "/attachments/att_1")).toHaveLength(1);
        expect(screen.getByTestId("url").textContent).toMatch(/^blob:attachment-/);
        expect(observer?.disconnected).toBe(true);
    });

    it("does not fetch while the attachment is outside the viewport", () => {
        FakeIntersectionObserver.instances = [];
        vi.stubGlobal("IntersectionObserver", FakeIntersectionObserver);
        const server = attachmentServer();
        render(<Probe />);

        const observer = FakeIntersectionObserver.instances[0];
        act(() => observer?.trigger(false));

        expect(server.callsFor("GET", "/attachments/att_1")).toHaveLength(0);
        expect(screen.getByTestId("status")).toHaveTextContent("idle");
    });

    it("revokes the object URL on unmount", async () => {
        attachmentServer();
        const view = render(<Probe />);
        await waitFor(() => expect(screen.getByTestId("status")).toHaveTextContent("ready"));
        const url = screen.getByTestId("url").textContent;
        expect(url).not.toBe("");

        view.unmount();
        expect(revokeObjectURL).toHaveBeenCalledWith(url);
    });

    it("revokes the object URL and refetches on organization switch", async () => {
        const server = attachmentServer();
        const view = render(<Probe orgId="org_1" />);
        await waitFor(() => expect(screen.getByTestId("status")).toHaveTextContent("ready"));
        const firstUrl = screen.getByTestId("url").textContent;

        view.rerender(<Probe orgId="org_2" />);

        await waitFor(() => expect(revokeObjectURL).toHaveBeenCalledWith(firstUrl));
        await waitFor(() => {
            expect(server.callsFor("GET", "/orgs/org_2/")).toHaveLength(1);
            expect(screen.getByTestId("status")).toHaveTextContent("ready");
        });
        expect(screen.getByTestId("url").textContent).not.toBe(firstUrl);
    });

    it("shows the error state and retries the fetch", async () => {
        let status = 404;
        const server = new FakeServer()
            .respond("GET", "/attachments/att_1", () => {
                if (status === 404) {
                    return { status: 404, body: { code: "not_found", message: "missing" } };
                }
                return { status: 200, text: "bytes", headers: { "content-type": "application/pdf" } };
            })
            .install();
        const user = userEvent.setup();
        render(<Probe />);

        await waitFor(() => expect(screen.getByTestId("status")).toHaveTextContent("error"));
        expect(server.callsFor("GET", "/attachments/att_1")).toHaveLength(1);

        status = 200;
        await user.click(screen.getByRole("button", { name: "retry" }));
        await waitFor(() => expect(screen.getByTestId("status")).toHaveTextContent("ready"));
        expect(server.callsFor("GET", "/attachments/att_1")).toHaveLength(2);
    });

    it("keeps at most three requests in flight", async () => {
        const resolvers: Array<(response: Response) => void> = [];
        const fetchMock = vi.fn(
            () =>
                new Promise<Response>((resolve) => {
                    resolvers.push(resolve);
                }),
        );
        vi.stubGlobal("fetch", fetchMock);

        render(
            <>
                {["att_1", "att_2", "att_3", "att_4", "att_5"].map((attachmentId) => (
                    <Probe key={attachmentId} attachmentId={attachmentId} />
                ))}
            </>,
        );

        await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(ATTACHMENT_MAX_IN_FLIGHT));
        expect(resolvers).toHaveLength(ATTACHMENT_MAX_IN_FLIGHT);

        await act(async () => {
            resolvers[0]?.(
                new Response("one", { status: 200, headers: { "content-type": "image/png" } }),
            );
            await Promise.resolve();
        });

        await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(ATTACHMENT_MAX_IN_FLIGHT + 1));

        for (let round = 0; round < 6; round += 1) {
            const current = resolvers.splice(0);
            if (current.length === 0 && fetchMock.mock.calls.length >= 5) break;
            await act(async () => {
                for (const resolve of current) {
                    resolve(
                        new Response("done", {
                            status: 200,
                            headers: { "content-type": "image/png" },
                        }),
                    );
                }
                await Promise.resolve();
            });
            if (fetchMock.mock.calls.length >= 5 && resolvers.length === 0) break;
        }
        expect(fetchMock).toHaveBeenCalledTimes(5);
    });

    it("keeps the total cached bytes within 64 MiB", async () => {
        expect(ATTACHMENT_CACHE_BYTES).toBe(64 * 1024 * 1024);
        const large = new ArrayBuffer(40 * 1024 * 1024);
        const huge = (text: string) =>
            ({
                status: 200,
                ok: true,
                headers: new Headers({ "content-type": "application/pdf" }),
                blob: async () => new Blob([large]),
                arrayBuffer: async () => large,
                text: async () => text,
            }) as unknown as Response;
        const fetchMock = vi.fn(async (input: RequestInfo | URL) => huge(String(input)));
        vi.stubGlobal("fetch", fetchMock);

        render(
            <>
                <Probe attachmentId="att_a" />
                <Probe attachmentId="att_b" />
            </>,
        );

        await waitFor(() => {
            expect(screen.getAllByTestId("status").every((node) => node.textContent === "ready")).toBe(
                true,
            );
        });
        expect(attachmentCacheBytes()).toBeLessThanOrEqual(ATTACHMENT_CACHE_BYTES);
        expect(attachmentCacheBytes()).toBe(40 * 1024 * 1024);
    });
});

function ManualProbe({
    orgId = "org_1",
    conversationId = "conv_1",
    attachmentId = "att_1",
}: {
    orgId?: string;
    conversationId?: string;
    attachmentId?: string;
}) {
    const source = useAttachmentSource({
        orgId,
        conversationId,
        attachmentId,
        manual: true,
    });
    return (
        <div>
            <span data-testid="manual-status">{source.status}</span>
            <span data-testid="manual-progress">
                {source.progress === null
                    ? ""
                    : `${source.progress.loaded}/${source.progress.total ?? "?"}`}
            </span>
            <span data-testid="manual-url">{source.url ?? ""}</span>
            <button type="button" onClick={source.load}>
                load
            </button>
        </div>
    );
}

describe("useAttachmentSource manual mode", () => {
    it("does not fetch until load is called and exposes progress", async () => {
        const total = 6_000_000;
        const first = new Uint8Array(2_520_000);
        const rest = new Uint8Array(total - first.length);
        const stream = new ReadableStream<Uint8Array>({
            start(controller) {
                controller.enqueue(first);
                controller.enqueue(rest);
                controller.close();
            },
        });
        const server = new FakeServer()
            .respond("GET", "/conversations/conv_1/attachments/att_1", {
                status: 200,
                stream,
                headers: {
                    "content-type": "audio/ogg",
                    "content-length": String(total),
                },
            })
            .install();
        const user = userEvent.setup();
        render(<ManualProbe />);

        expect(screen.getByTestId("manual-status")).toHaveTextContent("idle");
        expect(server.callsFor("GET", "/attachments/att_1")).toHaveLength(0);
        await user.click(screen.getByRole("button", { name: "load" }));
        await waitFor(() => expect(screen.getByTestId("manual-status")).toHaveTextContent("ready"));
        expect(server.callsFor("GET", "/attachments/att_1")).toHaveLength(1);
        expect(screen.getByTestId("manual-url").textContent).toMatch(/^blob:attachment-/);
        expect(screen.getByTestId("manual-progress").textContent).toBe("");
    });

    it("reports loaded bytes while the response is streaming", async () => {
        const total = 6_000_000;
        let controller: ReadableStreamDefaultController<Uint8Array> | null = null;
        const stream = new ReadableStream<Uint8Array>({
            start(inner) {
                controller = inner;
            },
        });
        new FakeServer()
            .respond("GET", "/attachments/att_1", {
                status: 200,
                stream,
                headers: {
                    "content-type": "audio/ogg",
                    "content-length": String(total),
                },
            })
            .install();
        const user = userEvent.setup();
        render(<ManualProbe />);
        await user.click(screen.getByRole("button", { name: "load" }));
        await waitFor(() => expect(screen.getByTestId("manual-status")).toHaveTextContent("loading"));
        await act(async () => {
            controller?.enqueue(new Uint8Array(2_520_000));
        });
        await waitFor(() =>
            expect(screen.getByTestId("manual-progress").textContent).toBe(
                `2520000/${total}`,
            ),
        );
        await act(async () => {
            controller?.enqueue(new Uint8Array(total - 2_520_000));
            controller?.close();
        });
        await waitFor(() => expect(screen.getByTestId("manual-status")).toHaveTextContent("ready"));
    });
});
