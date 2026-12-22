
import { vi } from "vitest";

export type Call = {
    "method": string;
    url: string;
    "headers": Record<string, string>;
    "body": unknown;
    "credentials"?: string;
    "raw"?: unknown;
};

type ApiResponse = {
    status: number;
    "body"?: unknown;
    text?: string;
    "headers"?: Record<string, string>;
    stream?: string | ReadableStream<Uint8Array>;
};

export function textStream(chunks: string[]): ReadableStream<Uint8Array> {
    const encoder = new TextEncoder();
    return new ReadableStream<Uint8Array>({
        start(controller) {
            for (const chunk of chunks) controller.enqueue(encoder.encode(chunk));
            controller.close();
        },
    });
}

type Route = {
    "method": string;
    "excerpt": string;
    "respond": (call: Call) => ApiResponse;
};

export class FakeServer {
    readonly "calls": Call[] = [];
    private "routes": Route[] = [];

    "respond"(
        method: string,
        excerpt: string,
        response: ApiResponse | ((call: Call) => ApiResponse),
    ): this {
        this["routes"].push({
            "method": method.toUpperCase(),
            "excerpt": excerpt,
            "respond": typeof response === "function" ? response : () => response,
        });
        return this;
    }

    "install"(): this {
        vi.stubGlobal(
            "fetch",
            vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
                const url =
                    typeof input === "string"
                        ? input
                        : input instanceof URL
                          ? input.toString()
                          : input.url;
                const method = (init?.method ?? "GET").toUpperCase();
                const headers: Record<string, string> = {};
                new Headers(init?.headers).forEach((value, key) => {
                    headers[key.toLowerCase()] = value;
                });
                let body: unknown;
                if (typeof init?.body === "string") {
                    try {
                        body = JSON.parse(init.body);
                    } catch {
                        body = init.body;
                    }
                }
                const call: Call = {
                    "method": method,
                    url,
                    "headers": headers,
                    "body": body,
                    "credentials": init?.credentials,
                    "raw": init?.body,
                };
                this["calls"].push(call);

                const route = this["routes"].find(
                    (candidate) =>
                        candidate["method"] === method && url.includes(candidate["excerpt"]),
                );
                if (!route) {
                    throw new Error(`no fake route for ${method} ${url}`);
                }
                const { status, "body": data, text, "headers": responseHeaders, stream } = route["respond"](call);
                const content =
                    text !== undefined
                        ? text
                        : data === undefined || status === 204
                          ? ""
                          : JSON.stringify(data);
                const response = {
                    status,
                    ok: status >= 200 && status < 300,
                    headers: new Headers(responseHeaders),
                    text: async () => content,
                    json: async () => JSON.parse(content),
                    blob: async () => new Blob([content]),
                    arrayBuffer: async () => new TextEncoder().encode(content).buffer,
                } as unknown as Response;
                if (stream !== undefined) {
                    const body = typeof stream === "string" ? textStream([stream]) : stream;
                    Object.defineProperty(response, "body", { value: body });
                }
                return response;
            }),
        );
        return this;
    }

    "callsFor"(method: string, excerpt: string): Call[] {
        return this["calls"].filter(
            (call) => call["method"] === method.toUpperCase() && call.url.includes(excerpt),
        );
    }
}

export function apiError(
    status: number,
    code: string,
    message: string,
    details: unknown = null,
): ApiResponse {
    return { status, "body": { code, message, details } };
}
