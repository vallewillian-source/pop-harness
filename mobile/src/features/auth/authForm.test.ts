jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);

import { ApiError } from "@console/api/client";
import {
    firstInvalid,
    loginFailure,
    passwordFits,
    readResetToken,
    recoveryFailureKey,
    signupFailure,
    validateSignup,
    validEmail,
    type SignupValues,
} from "./authForm";

const VALID_SIGNUP: SignupValues = {
    orgName: "Teste Auth",
    name: "Ana Souza",
    email: "ana@example.com",
    password: "a long password",
    confirm: "a long password",
    terms: true,
};

describe("authForm", () => {
    it("validates e-mail addresses and password length", () => {
        expect(validEmail("ana@example.com")).toBe(true);
        expect(validEmail(" ana@example.com ")).toBe(true);
        expect(validEmail("ana@")).toBe(false);
        expect(validEmail("")).toBe(false);
        expect(passwordFits("1234567")).toBe(false);
        expect(passwordFits("12345678")).toBe(true);
        expect(passwordFits("a".repeat(128))).toBe(true);
        expect(passwordFits("a".repeat(129))).toBe(false);
    });

    it("marks every missing signup field and accepts a complete form", () => {
        const empty = validateSignup({
            orgName: "",
            name: "",
            email: "ana@",
            password: "short",
            confirm: "",
            terms: false,
        });
        expect(empty).toEqual({
            orgName: "login.orgRequired",
            name: "login.nameRequired",
            email: "login.emailInvalid",
            password: "login.passwordLength",
            confirm: "login.confirmRequired",
            terms: "login.termsRequired",
        });
        expect(validateSignup(VALID_SIGNUP)).toEqual({});
        expect(
            validateSignup({ ...VALID_SIGNUP, confirm: "another long password" }),
        ).toEqual({ confirm: "login.confirmMismatch" });
    });

    it("returns the first invalid field in the declared order", () => {
        const fields = { name: "login.nameRequired", orgName: "login.orgRequired" };
        expect(firstInvalid(["orgName", "name", "email"], fields)).toBe("orgName");
        expect(firstInvalid(["email", "name"], { name: "login.nameRequired" })).toBe("name");
        expect(firstInvalid(["email"], {})).toBeNull();
    });

    it("maps login failures to fields and banners", () => {
        expect(loginFailure(new ApiError(401, "mfa_required", "mfa"), false)).toEqual({
            fields: {},
            banner: "login.totpRequired",
            needsTotp: true,
        });
        expect(loginFailure(new ApiError(401, "mfa_required", "mfa"), true)).toEqual({
            fields: { totp: "login.totpInvalid" },
            banner: null,
            needsTotp: true,
        });
        expect(loginFailure(new ApiError(401, "invalid_credentials", "bad"), false)).toEqual({
            fields: { password: "login.invalidCredentials" },
            banner: null,
            needsTotp: false,
        });
        expect(loginFailure(new ApiError(401, "other", "bad"), true)).toEqual({
            fields: { totp: "login.totpInvalid" },
            banner: null,
            needsTotp: true,
        });
        expect(loginFailure(new ApiError(429, "rate_limited", "slow"), false)).toEqual({
            fields: {},
            banner: "login.rateLimited",
            needsTotp: false,
        });
        expect(loginFailure(new ApiError(403, "forbidden", "denied"), false)).toEqual({
            fields: {},
            banner: "login.noWorkspace",
            needsTotp: false,
        });
        expect(loginFailure(new ApiError(0, "network", "offline"), false)).toEqual({
            fields: {},
            banner: "login.networkFailure",
            needsTotp: false,
        });
        expect(loginFailure(new Error("boom"), false)).toEqual({
            fields: {},
            banner: "login.unexpectedError",
            needsTotp: false,
        });
    });

    it("maps signup failures to the matching field or banner", () => {
        expect(
            signupFailure(new ApiError(409, "email_taken", "taken", { field: "email" })),
        ).toEqual({ fields: { email: "login.emailInUse" }, banner: null });
        expect(signupFailure(new ApiError(503, "unavailable", "later"))).toEqual({
            fields: {},
            banner: "login.signupUnavailable",
        });
        expect(signupFailure(new ApiError(404, "missing", "disabled"))).toEqual({
            fields: {},
            banner: "login.signupDisabled",
        });
        expect(
            signupFailure(
                new ApiError(400, "invalid_request", "field", { field: "organization_name" }),
            ),
        ).toEqual({ fields: { orgName: "login.orgRequired" }, banner: null });
        expect(
            signupFailure(new ApiError(400, "invalid_request", "field", { field: "accept_terms" })),
        ).toEqual({ fields: { terms: "login.termsRequired" }, banner: null });
        expect(signupFailure(new ApiError(400, "invalid_request", "unknown"))).toEqual({
            fields: {},
            banner: "login.signupGeneric",
        });
        expect(signupFailure(new ApiError(403, "forbidden", "denied"))).toEqual({
            fields: {},
            banner: "login.noWorkspace",
        });
        expect(signupFailure(new ApiError(429, "slow", "slow"))).toEqual({
            fields: {},
            banner: "login.rateLimited",
        });
        expect(signupFailure(new Error("boom"))).toEqual({
            fields: {},
            banner: "login.unexpectedError",
        });
    });

    it("maps password recovery failures and reads the reset token", () => {
        expect(recoveryFailureKey(new ApiError(400, "invalid", "expired"))).toBe(
            "login.resetInvalid",
        );
        expect(recoveryFailureKey(new ApiError(429, "slow", "slow"))).toBe("login.rateLimited");
        expect(recoveryFailureKey(new ApiError(0, "network", "offline"))).toBe(
            "login.networkFailure",
        );
        expect(recoveryFailureKey(new Error("boom"))).toBe("login.unexpectedError");
        expect(readResetToken(" reset-token ")).toBe("reset-token");
        expect(readResetToken(["first-token"])).toBe("first-token");
        expect(readResetToken("   ")).toBeNull();
        expect(readResetToken(undefined)).toBeNull();
    });
});
