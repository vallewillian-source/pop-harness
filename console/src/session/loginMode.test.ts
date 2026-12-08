import { describe, expect, it } from "vitest";
import { loginMode } from "./loginMode";

describe("loginMode", () => {
    it("shows the account screen when pop-auth backs the Console", () => {
        expect(loginMode("external")).toBe("account");
        expect(loginMode("token+external")).toBe("account");
    });

    it("shows the token screen for a standalone Harness", () => {
        expect(loginMode("token")).toBe("token");
    });
});
