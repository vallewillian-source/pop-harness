import { describe, expect, it, vi } from "vitest";
import { createInvokeApi, requireInvokeApi } from "./invoke.js";
import type { TauriInternals, TauriListenHandler } from "./invoke.js";

describe("createInvokeApi", () => {
    it("returns null when Tauri internals are absent", () => {
        expect(createInvokeApi({})).toBeNull();
    });

    it("forwards invoke with and without arguments", async () => {
        const internals: TauriInternals = {
            invoke: vi.fn((_cmd: string, _args?: Record<string, unknown>) =>
                Promise.resolve("result"),
            ),
            listen: vi.fn((_event: string, _handler: TauriListenHandler) =>
                Promise.resolve(() => undefined),
            ),
        };
        const api = createInvokeApi({ __TAURI_INTERNALS__: internals });
        expect(api).not.toBeNull();
        if (api === null) {
            throw new Error("expected an invoke api");
        }
        await expect(api.invoke("desktop_get_server")).resolves.toBe("result");
        expect(internals.invoke).toHaveBeenLastCalledWith("desktop_get_server");
        await expect(api.invoke("desktop_choose", { choice: "local" })).resolves.toBe("result");
        expect(internals.invoke).toHaveBeenLastCalledWith("desktop_choose", { choice: "local" });
    });

    it("forwards listen registrations", async () => {
        const release = (): void => undefined;
        const internals: TauriInternals = {
            invoke: () => Promise.resolve(null),
            listen: vi.fn((_event: string, _handler: TauriListenHandler) =>
                Promise.resolve(release),
            ),
        };
        const api = requireInvokeApi({ __TAURI_INTERNALS__: internals });
        const handler = (_event: { payload: unknown }): void => undefined;
        await expect(api.listen("console-host-activate", handler)).resolves.toBe(release);
        expect(internals.listen).toHaveBeenCalledWith("console-host-activate", handler);
    });

    it("requireInvokeApi throws when Tauri internals are absent", () => {
        expect(() => requireInvokeApi({})).toThrow("Tauri internals are not available");
    });
});
