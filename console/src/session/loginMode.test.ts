import { describe, expect, it } from "vitest";
import { loginMode, showsTokenScreen, tokenPlaceholderKey, usesExternalIdentity } from "./loginMode";

const account = { auth_mode: "external", pop_auth: true } as const;
const combined = { auth_mode: "token+external", pop_auth: true } as const;
const token = { auth_mode: "token", pop_auth: false } as const;

describe("usesExternalIdentity", () => {
    it("follows the modes that accept the issuer token", () => {
        expect(usesExternalIdentity("external")).toBe(true);
        expect(usesExternalIdentity("token+external")).toBe(true);
        expect(usesExternalIdentity("token")).toBe(false);
    });
});

describe("loginMode", () => {
    it("shows the account screen when pop-auth backs the Console", () => {
        expect(loginMode(account)).toBe("account");
        expect(loginMode(combined)).toBe("account");
    });

    it("keeps the token screen for a standalone Harness", () => {
        expect(loginMode(token)).toBe("token");
        expect(loginMode({ auth_mode: "token", pop_auth: true })).toBe("token");
    });

    it("keeps the token screen for a generic external provider", () => {
        expect(loginMode({ auth_mode: "external", pop_auth: false })).toBe("token");
        expect(loginMode({ auth_mode: "token+external", pop_auth: false })).toBe("token");
    });
});

describe("showsTokenScreen", () => {
    it("offers the installation token screen outside the POP Atende account mode", () => {
        expect(showsTokenScreen(token)).toBe(true);
        expect(showsTokenScreen({ auth_mode: "external", pop_auth: false })).toBe(true);
        expect(showsTokenScreen({ auth_mode: "token+external", pop_auth: false })).toBe(true);
    });

    it("hides it on the POP Atende account modes, even when the server also accepts tokens", () => {
        expect(showsTokenScreen(account)).toBe(false);
        expect(showsTokenScreen(combined)).toBe(false);
    });
});

describe("tokenPlaceholderKey", () => {
    it("names only what the server accepts in each mode", () => {
        expect(tokenPlaceholderKey("token")).toBe("login.tokenPlaceholderInstall");
        expect(tokenPlaceholderKey("external")).toBe("login.tokenPlaceholderExternal");
        expect(tokenPlaceholderKey("token+external")).toBe("login.tokenPlaceholder");
    });
});
