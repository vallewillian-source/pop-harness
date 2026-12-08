import { describe, expect, it } from "vitest";
import { loginMode, showsTokenScreen } from "./loginMode";

describe("loginMode", () => {
    it("shows the account screen when pop-auth backs the Console", () => {
        expect(loginMode("external")).toBe("account");
        expect(loginMode("token+external")).toBe("account");
    });

    it("shows the token screen for a standalone Harness", () => {
        expect(loginMode("token")).toBe("token");
    });
});

describe("showsTokenScreen", () => {
    it("offers the installation token screen only on the standalone Harness", () => {
        expect(showsTokenScreen("token")).toBe(true);
    });

    it("hides it on the account modes, even when the server also accepts tokens", () => {
        expect(showsTokenScreen("external")).toBe(false);
        expect(showsTokenScreen("token+external")).toBe(false);
    });
});
