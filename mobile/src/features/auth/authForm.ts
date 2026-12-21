import { ApiError } from "@console/api/client";
import { errorField } from "@console/session/human";

const EMAIL_PATTERN = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
const MIN_PASSWORD = 8;
const MAX_PASSWORD = 128;
const MAX_NAME = 120;

export type SignupField = "orgName" | "name" | "email" | "password" | "confirm" | "terms";

export type SignupValues = {
    orgName: string;
    name: string;
    email: string;
    password: string;
    confirm: string;
    terms: boolean;
};

export type FieldErrors<Field extends string> = Partial<Record<Field, string>>;

export type FormOutcome<Field extends string> = {
    fields: FieldErrors<Field>;
    banner: string | null;
};

export const SIGNUP_ORDER: SignupField[] = [
    "orgName",
    "name",
    "email",
    "password",
    "confirm",
    "terms",
];

export function validEmail(value: string): boolean {
    return EMAIL_PATTERN.test(value.trim());
}

export function passwordFits(value: string): boolean {
    const size = [...value].length;
    return size >= MIN_PASSWORD && size <= MAX_PASSWORD;
}

function nameFits(value: string): boolean {
    const clean = value.trim();
    return clean !== "" && [...clean].length <= MAX_NAME;
}

export function validateSignup(values: SignupValues): FieldErrors<SignupField> {
    const fields: FieldErrors<SignupField> = {};
    if (!nameFits(values.orgName)) fields.orgName = "login.orgRequired";
    if (!nameFits(values.name)) fields.name = "login.nameRequired";
    if (!validEmail(values.email)) fields.email = "login.emailInvalid";
    if (!passwordFits(values.password)) fields.password = "login.passwordLength";
    if (values.confirm === "") fields.confirm = "login.confirmRequired";
    else if (values.confirm !== values.password) fields.confirm = "login.confirmMismatch";
    if (!values.terms) fields.terms = "login.termsRequired";
    return fields;
}

export function firstInvalid<Field extends string>(
    order: readonly Field[],
    fields: FieldErrors<Field>,
): Field | null {
    return order.find((field) => fields[field] !== undefined) ?? null;
}

const SERVER_FIELDS: Record<string, SignupField> = {
    organization_name: "orgName",
    display_name: "name",
    email: "email",
    password: "password",
    accept_terms: "terms",
};

const FIELD_MESSAGES: Record<SignupField, string> = {
    orgName: "login.orgRequired",
    name: "login.nameRequired",
    email: "login.emailInvalid",
    password: "login.passwordLength",
    confirm: "login.confirmMismatch",
    terms: "login.termsRequired",
};

function commonBanner(error: unknown): string | null {
    if (!(error instanceof ApiError)) return "login.unexpectedError";
    if (error.noServer) return "login.networkFailure";
    if (error.status === 429) return "login.rateLimited";
    if (error.forbidden) return "login.noWorkspace";
    return null;
}

export function signupFailure(error: unknown): FormOutcome<SignupField> {
    const common = commonBanner(error);
    if (common !== null) return { fields: {}, banner: common };
    const apiError = error as ApiError;
    if (apiError.status === 409 || apiError.code === "email_taken") {
        return { fields: { email: "login.emailInUse" }, banner: null };
    }
    if (apiError.code === "signup_unavailable" || apiError.status === 503) {
        return { fields: {}, banner: "login.signupUnavailable" };
    }
    if (apiError.code === "signup_disabled" || apiError.status === 404) {
        return { fields: {}, banner: "login.signupDisabled" };
    }
    if (apiError.status === 400) {
        const field = SERVER_FIELDS[errorField(apiError) ?? ""];
        if (field !== undefined) {
            return { fields: { [field]: FIELD_MESSAGES[field] }, banner: null };
        }
    }
    return { fields: {}, banner: "login.signupGeneric" };
}

export type LoginField = "email" | "password" | "totp";

export type LoginFailure = FormOutcome<LoginField> & { needsTotp: boolean };

export function loginFailure(error: unknown, sentTotp: boolean): LoginFailure {
    const common = commonBanner(error);
    if (common !== null) return { fields: {}, banner: common, needsTotp: false };
    const apiError = error as ApiError;
    if (apiError.unauthorized && apiError.code === "mfa_required") {
        return sentTotp
            ? { fields: { totp: "login.totpInvalid" }, banner: null, needsTotp: true }
            : { fields: {}, banner: "login.totpRequired", needsTotp: true };
    }
    if (apiError.unauthorized) {
        return sentTotp
            ? { fields: { totp: "login.totpInvalid" }, banner: null, needsTotp: true }
            : { fields: { password: "login.invalidCredentials" }, banner: null, needsTotp: false };
    }
    return { fields: {}, banner: "login.unexpectedError", needsTotp: false };
}

export function recoveryFailureKey(error: unknown): string {
    if (!(error instanceof ApiError)) return "login.unexpectedError";
    if (error.noServer) return "login.networkFailure";
    if (error.status === 429) return "login.rateLimited";
    if (error.status === 400) return "login.resetInvalid";
    return "login.unexpectedError";
}

export function readResetToken(value: unknown): string | null {
    const raw = Array.isArray(value) ? value[0] : value;
    if (typeof raw !== "string") return null;
    const trimmed = raw.trim();
    return trimmed === "" ? null : trimmed;
}
