jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);

import { configurePlatform } from "@console/platform";
import {
    fetchContactsAvailable,
    parseContactsAvailable,
    resetContactsCapabilityCache,
} from "./contactsCapability";

function response(status: number, body: unknown): Response {
    const text = JSON.stringify(body);
    return {
        status,
        ok: status >= 200 && status < 300,
        headers: new Headers({ "content-type": "application/json" }),
        text: async () => text,
        json: async () => body,
    } as unknown as Response;
}

beforeEach(() => {
    resetContactsCapabilityCache();
});

describe("contacts capability", () => {
    it("reads the contacts availability from the capabilities payload", () => {
        expect(parseContactsAvailable({ contacts: { available: true } })).toBe(true);
        expect(parseContactsAvailable({ contacts: { available: false } })).toBe(false);
        expect(parseContactsAvailable({ llm: { configured: true } })).toBe(false);
        expect(parseContactsAvailable({ contacts: null })).toBe(false);
        expect(parseContactsAvailable(null)).toBe(false);
    });

    it("reports contacts when the server advertises them", async () => {
        const fetchMock = jest.fn(async (url: string | URL | Request) => {
            expect(String(url)).toBe("/admin/v1/orgs/org_1/capabilities");
            return response(200, { contacts: { available: true } });
        });
        configurePlatform({ fetch: fetchMock as never });
        await expect(fetchContactsAvailable("org_1")).resolves.toBe(true);
        await expect(fetchContactsAvailable("org_1")).resolves.toBe(true);
        expect(fetchMock).toHaveBeenCalledTimes(1);
    });

    it("reports no contacts against an old server", async () => {
        configurePlatform({
            fetch: jest.fn(async () =>
                response(200, { llm: { configured: false } }),
            ) as never,
        });
        await expect(fetchContactsAvailable("org_1")).resolves.toBe(false);
    });

    it("reports no contacts when the capabilities route is missing", async () => {
        configurePlatform({
            fetch: jest.fn(async () =>
                response(404, { code: "not_found", message: "not found" }),
            ) as never,
        });
        await expect(fetchContactsAvailable("org_2")).resolves.toBe(false);
    });

    it("reports no contacts when the network fails", async () => {
        configurePlatform({
            fetch: jest.fn(async () => {
                throw new Error("offline");
            }) as never,
        });
        await expect(fetchContactsAvailable("org_3")).resolves.toBe(false);
    });
});
