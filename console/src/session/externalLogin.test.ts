import { afterEach, describe, expect, it, vi } from "vitest";
import { stubLocation } from "../testing/location";
import { DEFAULT_UI_CONFIG } from "../ui/config";
import { eraseFragment, externalLoginAddress, readFragmentToken } from "./externalLogin";

const CONFIGURED = {
    ...DEFAULT_UI_CONFIG,
    login_url: "https://identity.example.com/sign-in",
    return_param: "return_to",
    token_param: "token",
};

afterEach(() => {
    vi.unstubAllGlobals();
    window.history.replaceState(null, "", "/");
});

describe("externalLoginAddress", () => {
    it("builds the external login address with the return parameter and the encoded console route", () => {
        expect(
            externalLoginAddress(
                CONFIGURED,
                "https://console.example.com",
                "/orgs/org_1/agents/ag_1",
                "?tab=routing",
            ),
        ).toBe(
            "https://identity.example.com/sign-in?return_to=https%3A%2F%2Fconsole.example.com%2Forgs%2Forg_1%2Fagents%2Fag_1%3Ftab%3Drouting",
        );
    });

    it("uses the configured return parameter", () => {
        expect(
            externalLoginAddress(
                { ...CONFIGURED, return_param: "next" },
                "http://127.0.0.1:7480",
                "/orgs",
                "",
            ),
        ).toBe("https://identity.example.com/sign-in?next=http%3A%2F%2F127.0.0.1%3A7480%2Forgs");
    });

    it("returns null without a login URL", () => {
        expect(externalLoginAddress(DEFAULT_UI_CONFIG, "http://127.0.0.1:7480", "/orgs", "")).toBeNull();
        expect(
            externalLoginAddress(
                { ...DEFAULT_UI_CONFIG, login_url: "   " },
                "http://127.0.0.1:7480",
                "/orgs",
                "",
            ),
        ).toBeNull();
    });
});

describe("readFragmentToken", () => {
    it("reads the token from the default parameter", () => {
        expect(readFragmentToken("#token=abc", "token")).toBe("abc");
        expect(readFragmentToken("#access_token=xyz", "access_token")).toBe("xyz");
    });

    it("decodes the token and finds it among other parameters", () => {
        expect(readFragmentToken("#state=1&token=a%20b", "token")).toBe("a b");
    });

    it("ignores the fragment without the configured parameter", () => {
        expect(readFragmentToken("#other=1", "token")).toBeNull();
        expect(readFragmentToken("", "token")).toBeNull();
        expect(readFragmentToken("#token=", "token")).toBeNull();
        expect(readFragmentToken("#token=abc", "")).toBeNull();
    });

    it("does not confuse a parameter that ends with the configured name", () => {
        expect(readFragmentToken("#id_token=abc", "token")).toBeNull();
    });
});

describe("eraseFragment", () => {
    it("keeps the path and the query and removes the fragment", () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/agents?tab=routing#token=abc");

        eraseFragment();

        expect(location.hash).toBe("");
        expect(location.pathname).toBe("/orgs/org_1/agents");
        expect(location.search).toBe("?tab=routing");
        expect(location.assign).not.toHaveBeenCalled();
    });

    it("leaves the address alone without a fragment", () => {
        const location = stubLocation("https://console.example.com/login");

        eraseFragment();

        expect(location.href).toBe("https://console.example.com/login");
    });
});
