import {
    useCallback,
    useEffect,
    useRef,
    useState,
    type CSSProperties,
    type FormEvent,
    type ReactNode,
} from "react";
import { useNavigate } from "react-router-dom";
import {
    SofaButton,
    SofaField,
    SofaInput,
    SofaSkeleton,
    SofaTag,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../../api/client";
import { useI18n } from "../../../i18n";
import { directoryAccept as enUSDirectoryAccept } from "../../../i18n/en-US/directoryAccept";
import { directoryAccept as ptBRDirectoryAccept } from "../../../i18n/pt-BR/directoryAccept";
import { passwordFits, validEmail } from "../../../screens/auth/authForm";
import {
    AccountLayout,
    AuthCard,
    AuthCardHead,
    FormAlert,
    SecretInput,
    controlProps,
    focusField,
    hintMore,
} from "../../../screens/auth/AuthLayout";
import { eraseFragment } from "../../../session/externalLogin";
import type { HumanAuth } from "../../../session/human";
import {
    resolveDefaultOrgPath,
    useSession,
    type Session,
} from "../../../session/Session";
import {
    acceptInvitation,
    previewInvitation,
    type InvitationPreview,
} from "./api";

type Copy = Record<keyof typeof ptBRDirectoryAccept, string>;
type MessageKey = keyof typeof ptBRDirectoryAccept;
type Phase = "missing" | "loading" | "ready" | "invalid" | "disabled" | "rate" | "error";
type Mode = "create" | "signin";
type AcceptSource = "create" | "signin" | "session";
type Field = "name" | "email" | "password" | "confirm" | "totp";
type FieldErrors = Partial<Record<Field, MessageKey>>;

const FIELD_IDS: Record<Field, string> = {
    name: "poph-accept-name",
    email: "poph-accept-email",
    password: "poph-accept-password",
    confirm: "poph-accept-confirm",
    totp: "poph-accept-totp",
};

const FIELD_ORDER: readonly Field[] = ["name", "email", "password", "confirm", "totp"];

const PREVIEW_STYLE: CSSProperties = {
    display: "grid",
    gap: "8px",
    margin: "0 0 24px",
    padding: "14px 16px",
    borderRadius: "10px",
    background: "var(--poph-auth-tint)",
};

const PREVIEW_ROW_STYLE: CSSProperties = {
    display: "flex",
    alignItems: "center",
    justifyContent: "space-between",
    gap: "16px",
    margin: 0,
};

const PREVIEW_TERM_STYLE: CSSProperties = {
    color: "var(--pop-text-muted-card, var(--pop-text-muted))",
    fontSize: "12px",
    lineHeight: "18px",
};

const PREVIEW_VALUE_STYLE: CSSProperties = {
    margin: 0,
    color: "var(--pop-text-primary)",
    fontSize: "13px",
    lineHeight: "18px",
    textAlign: "right",
    overflowWrap: "anywhere",
};

const TEXT_BUTTON_STYLE: CSSProperties = {
    padding: 0,
    border: 0,
    background: "none",
    font: "inherit",
    cursor: "pointer",
};

function fill(template: string, params: Record<string, string>): string {
    return template.replace(/\{(\w+)\}/g, (match, name: string) => params[name] ?? match);
}

function readInvitationToken(hash: string): string | null {
    const raw = hash.startsWith("#") ? hash.slice(1) : hash;
    const clean = raw.trim();
    if (clean === "") return null;
    try {
        const decoded = decodeURIComponent(clean);
        return decoded === "" ? null : decoded;
    } catch {
        return clean;
    }
}

function readExpiry(value: string | number): Date | null {
    if (typeof value === "number") {
        const millis = value > 1_000_000_000_000 ? value : value * 1000;
        const date = new Date(millis);
        return Number.isFinite(date.getTime()) ? date : null;
    }
    const numeric = Number(value);
    if (value.trim() !== "" && Number.isFinite(numeric)) return readExpiry(numeric);
    const parsed = Date.parse(value);
    return Number.isFinite(parsed) ? new Date(parsed) : null;
}

function invitedOrgPath(orgs: Session["orgs"], invitation: InvitationPreview): string {
    const tenant = orgs.find(
        (org) => org.external_tenant_id === invitation.organization.id,
    );
    const named = orgs.find((org) => org.name === invitation.organization.name);
    const org = tenant ?? named;
    if (org === undefined) return resolveDefaultOrgPath(orgs);
    return `/orgs/${encodeURIComponent(org.id)}/inicio`;
}

function firstInvalid(fields: FieldErrors): Field | null {
    return FIELD_ORDER.find((field) => fields[field] !== undefined) ?? null;
}

function apiFailure(error: unknown): ApiError | null {
    return error instanceof ApiError ? error : null;
}

function TextButton({ onClick, children }: { onClick: () => void; children: ReactNode }) {
    return (
        <button
            type="button"
            className="poph-auth__switch-link"
            style={TEXT_BUTTON_STYLE}
            onClick={onClick}
        >
            {children}
        </button>
    );
}

function InvitationCard({
    eyebrow,
    title,
    subtitle,
    titleId,
    children,
}: {
    eyebrow: string;
    title: string;
    subtitle: string;
    titleId: string;
    children: ReactNode;
}) {
    return (
        <AccountLayout pitch="login">
            <AuthCard titleId={titleId}>
                <AuthCardHead
                    titleId={titleId}
                    eyebrow={eyebrow}
                    title={title}
                    subtitle={subtitle}
                />
                {children}
            </AuthCard>
        </AccountLayout>
    );
}

export function AcceptInvitationScreen() {
    const { locale, formatDateTime } = useI18n();
    const copy: Copy = locale === "pt-BR" ? ptBRDirectoryAccept : enUSDirectoryAccept;
    const navigate = useNavigate();
    const { session, booting, signInWithPassword, signOut, adoptHumanSession } = useSession();
    const [token, setToken] = useState<string | null>(() => readInvitationToken(window.location.hash));
    const [phase, setPhase] = useState<Phase>(() => (token === null ? "missing" : "loading"));
    const [invitation, setInvitation] = useState<InvitationPreview | null>(null);
    const [mode, setMode] = useState<Mode>("create");
    const [name, setName] = useState("");
    const [email, setEmail] = useState("");
    const [password, setPassword] = useState("");
    const [confirm, setConfirm] = useState("");
    const [totp, setTotp] = useState("");
    const [needsTotp, setNeedsTotp] = useState(false);
    const [fields, setFields] = useState<FieldErrors>({});
    const [banner, setBanner] = useState<MessageKey | null>(null);
    const [sending, setSending] = useState(false);
    const [pendingAuth, setPendingAuth] = useState<HumanAuth | null>(null);
    const started = useRef(false);
    const submitting = useRef(false);
    const previewing = useRef(false);
    const requestId = useRef(0);

    const loadPreview = useCallback(async () => {
        if (token === null || previewing.current) return;
        previewing.current = true;
        const id = requestId.current + 1;
        requestId.current = id;
        setPhase("loading");
        setBanner(null);
        try {
            const preview = await previewInvitation(token);
            if (id !== requestId.current) return;
            setInvitation(preview);
            setPhase("ready");
        } catch (error) {
            if (id !== requestId.current) return;
            setInvitation(null);
            const failure = apiFailure(error);
            if (failure?.status === 404 || failure?.code === "invitation_disabled") {
                setPhase("disabled");
            } else if (failure?.status === 400 || failure?.code === "invitation_unavailable") {
                setPhase("invalid");
            } else if (failure?.status === 429 || failure?.code === "rate_limited") {
                setPhase("rate");
            } else {
                setPhase("error");
            }
        } finally {
            previewing.current = false;
        }
    }, [token]);

    useEffect(() => {
        if (started.current) return;
        started.current = true;
        if (token === null) return;
        eraseFragment();
        void loadPreview();
    }, [loadPreview, token]);

    const activeSession = session !== null && session.kind === "human" ? session : null;
    const signedIn = activeSession !== null && mode !== "signin";

    function fieldError(field: Field): string | undefined {
        const key = fields[field];
        return key === undefined ? undefined : copy[key];
    }

    function clearField(field: Field): void {
        setFields((current) => {
            if (current[field] === undefined) return current;
            const next = { ...current };
            delete next[field];
            return next;
        });
    }

    function focusInvalid(errors: FieldErrors): void {
        const target = firstInvalid(errors);
        if (target !== null) focusField(FIELD_IDS[target]);
    }

    function prefillSignedInEmail(): void {
        if (activeSession?.user?.email) setEmail(activeSession.user.email);
    }

    async function finishAcceptance(auth: HumanAuth, preview: InvitationPreview): Promise<void> {
        try {
            const adopted = await adoptHumanSession(auth);
            setPendingAuth(null);
            navigate(invitedOrgPath(adopted.orgs, preview), { replace: true });
        } catch {
            setPendingAuth(auth);
            setBanner("joinFailed");
        }
    }

    function applyAcceptFailure(error: unknown, source: AcceptSource): void {
        const failure = apiFailure(error);
        if (failure === null) {
            setBanner("acceptFailed");
            return;
        }
        if (failure.status === 404 || failure.code === "invitation_disabled") {
            setPhase("disabled");
            return;
        }
        if (failure.status === 400 || failure.code === "invitation_unavailable") {
            if (source === "session") {
                setMode("signin");
                setBanner("differentAccount");
                prefillSignedInEmail();
            } else {
                setPhase("invalid");
            }
            return;
        }
        if (failure.status === 429 || failure.code === "rate_limited") {
            setBanner("rateLimited");
            return;
        }
        if (failure.status === 401 && failure.code === "mfa_required") {
            setMode("signin");
            setBanner("mfaRequired");
            setFields({});
            setNeedsTotp(false);
            prefillSignedInEmail();
            focusField(FIELD_IDS.password);
            return;
        }
        if (failure.status === 401) {
            setMode("signin");
            setBanner("sessionExpired");
            setFields({});
            setNeedsTotp(false);
            prefillSignedInEmail();
            return;
        }
        if (
            failure.status === 409 ||
            failure.code === "email_taken" ||
            failure.code === "account_exists"
        ) {
            setMode("signin");
            setBanner("accountExists");
            setFields({});
            setNeedsTotp(false);
            setEmail("");
            return;
        }
        if (failure.noServer) {
            setBanner("networkFailure");
            return;
        }
        setBanner("acceptFailed");
    }

    function handleSignInFailure(error: unknown, sentTotp: boolean): void {
        const failure = apiFailure(error);
        if (failure === null) {
            setBanner("unexpected");
            return;
        }
        if (failure.noServer) {
            setBanner("networkFailure");
            return;
        }
        if (failure.status === 429) {
            setBanner("rateLimited");
            return;
        }
        if (failure.status === 401 && failure.code === "mfa_required") {
            setNeedsTotp(true);
            setFields(sentTotp ? { totp: "totpInvalid" } : {});
            setBanner(sentTotp ? null : "mfaRequired");
            focusField(FIELD_IDS.totp);
            return;
        }
        if (failure.status === 401) {
            setFields({ password: "invalidCredentials" });
            setBanner(null);
            focusField(FIELD_IDS.password);
            return;
        }
        setBanner("unexpected");
    }

    async function submitCreate(event: FormEvent): Promise<void> {
        event.preventDefault();
        if (submitting.current || token === null || invitation === null) return;
        const local: FieldErrors = {};
        if (name.trim() === "") local.name = "nameRequired";
        if (!passwordFits(password)) local.password = "passwordLength";
        if (confirm === "") local.confirm = "confirmRequired";
        else if (confirm !== password) local.confirm = "confirmMismatch";
        setBanner(null);
        setFields(local);
        if (firstInvalid(local) !== null) {
            focusInvalid(local);
            return;
        }
        submitting.current = true;
        setSending(true);
        try {
            const auth = await acceptInvitation({
                token,
                display_name: name.trim(),
                password,
            });
            setToken(null);
            await finishAcceptance(auth, invitation);
        } catch (error) {
            applyAcceptFailure(error, "create");
        } finally {
            submitting.current = false;
            setSending(false);
        }
    }

    async function submitSignIn(event: FormEvent): Promise<void> {
        event.preventDefault();
        if (submitting.current || token === null || invitation === null) return;
        const local: FieldErrors = {};
        if (!validEmail(email)) local.email = "emailInvalid";
        if (password === "") local.password = "passwordRequired";
        const sentTotp = needsTotp && totp.trim() !== "";
        if (needsTotp && !sentTotp) local.totp = "totpRequired";
        setBanner(null);
        setFields(local);
        if (firstInvalid(local) !== null) {
            focusInvalid(local);
            return;
        }
        submitting.current = true;
        setSending(true);
        try {
            try {
                await signInWithPassword(email, password, sentTotp ? totp : undefined);
            } catch (error) {
                handleSignInFailure(error, sentTotp);
                return;
            }
            setNeedsTotp(false);
            try {
                const auth = await acceptInvitation({ token });
                setToken(null);
                await finishAcceptance(auth, invitation);
            } catch (error) {
                applyAcceptFailure(error, "signin");
            }
        } finally {
            submitting.current = false;
            setSending(false);
        }
    }

    async function submitSignedIn(): Promise<void> {
        if (submitting.current || token === null || invitation === null) return;
        submitting.current = true;
        setSending(true);
        setBanner(null);
        setFields({});
        try {
            const auth = await acceptInvitation({ token });
            setToken(null);
            await finishAcceptance(auth, invitation);
        } catch (error) {
            applyAcceptFailure(error, "session");
        } finally {
            submitting.current = false;
            setSending(false);
        }
    }

    async function retryJoin(): Promise<void> {
        if (submitting.current || pendingAuth === null || invitation === null) return;
        submitting.current = true;
        setSending(true);
        setBanner(null);
        try {
            await finishAcceptance(pendingAuth, invitation);
        } finally {
            submitting.current = false;
            setSending(false);
        }
    }

    function useAnotherAccount(): void {
        signOut();
        setMode("signin");
        setBanner(null);
        setFields({});
        setNeedsTotp(false);
        setPassword("");
        setTotp("");
        setEmail(activeSession?.user?.email ?? "");
        focusField(FIELD_IDS.password);
    }

    function switchToSignIn(): void {
        setMode("signin");
        setBanner(null);
        setFields({});
        setNeedsTotp(false);
        focusField(FIELD_IDS.email);
    }

    function switchToCreate(): void {
        setMode("create");
        setBanner(null);
        setFields({});
        setNeedsTotp(false);
        focusField(FIELD_IDS.name);
    }

    const orgName = invitation?.organization.name ?? "";
    const alert = banner === null ? null : copy[banner];

    if (phase === "missing") {
        return (
            <InvitationCard
                titleId="poph-accept-title"
                eyebrow={copy.eyebrow}
                title={copy.missingTitle}
                subtitle={copy.missingBody}
            >
                <SofaButton
                    type="button"
                    variant="primary"
                    fullWidth
                    className="poph-auth__submit"
                    onClick={() => navigate("/login")}
                >
                    {copy.goToLogin}
                </SofaButton>
            </InvitationCard>
        );
    }

    if (booting || phase === "loading") {
        return (
            <InvitationCard
                titleId="poph-accept-title"
                eyebrow={copy.eyebrow}
                title={copy.loadingTitle}
                subtitle={copy.loadingBody}
            >
                <div role="status" aria-live="polite">
                    <SofaSkeleton height={18} lines={3} />
                </div>
            </InvitationCard>
        );
    }

    if (phase === "invalid") {
        return (
            <InvitationCard
                titleId="poph-accept-title"
                eyebrow={copy.eyebrow}
                title={copy.invalidTitle}
                subtitle={
                    invitation === null
                        ? copy.invalidBodyUnknown
                        : fill(copy.invalidBody, { organization: invitation.organization.name })
                }
            >
                <SofaButton
                    type="button"
                    variant="primary"
                    fullWidth
                    className="poph-auth__submit"
                    onClick={() => navigate("/login")}
                >
                    {copy.goToLogin}
                </SofaButton>
            </InvitationCard>
        );
    }

    if (phase === "disabled") {
        return (
            <InvitationCard
                titleId="poph-accept-title"
                eyebrow={copy.eyebrow}
                title={copy.disabledTitle}
                subtitle={copy.disabledBody}
            >
                <SofaButton
                    type="button"
                    variant="primary"
                    fullWidth
                    className="poph-auth__submit"
                    onClick={() => navigate("/login")}
                >
                    {copy.goToLogin}
                </SofaButton>
            </InvitationCard>
        );
    }

    if (phase === "rate" || phase === "error") {
        return (
            <InvitationCard
                titleId="poph-accept-title"
                eyebrow={copy.eyebrow}
                title={phase === "rate" ? copy.rateTitle : copy.errorTitle}
                subtitle={phase === "rate" ? copy.rateBody : copy.errorBody}
            >
                <SofaButton
                    type="button"
                    variant="primary"
                    fullWidth
                    loading={sending}
                    className="poph-auth__submit"
                    onClick={() => void loadPreview()}
                >
                    {copy.retry}
                </SofaButton>
                <p className="poph-auth__switch">
                    <TextButton onClick={() => navigate("/login")}>{copy.goToLogin}</TextButton>
                </p>
            </InvitationCard>
        );
    }

    if (invitation === null) {
        return (
            <InvitationCard
                titleId="poph-accept-title"
                eyebrow={copy.eyebrow}
                title={copy.errorTitle}
                subtitle={copy.errorBody}
            >
                <SofaButton
                    type="button"
                    variant="primary"
                    fullWidth
                    className="poph-auth__submit"
                    onClick={() => void loadPreview()}
                >
                    {copy.retry}
                </SofaButton>
            </InvitationCard>
        );
    }

    const expiry = readExpiry(invitation.expires_at);
    const role = invitation.role.toUpperCase();
    const roleTier = role === "OWNER" || role === "ADMIN" ? "strong" : "default";
    const title = signedIn
        ? copy.signedInTitle
        : mode === "signin"
          ? copy.signInTitle
          : fill(copy.createTitle, { organization: orgName });
    const subtitle = signedIn
        ? fill(copy.signedInSubtitle, { organization: orgName })
        : mode === "signin"
          ? fill(copy.signInSubtitle, { organization: orgName })
          : copy.createSubtitle;

    return (
        <InvitationCard
            titleId="poph-accept-title"
            eyebrow={copy.eyebrow}
            title={title}
            subtitle={subtitle}
        >
            <dl style={PREVIEW_STYLE}>
                <div style={PREVIEW_ROW_STYLE}>
                    <dt style={PREVIEW_TERM_STYLE}>{copy.organizationLabel}</dt>
                    <dd style={PREVIEW_VALUE_STYLE}>{orgName}</dd>
                </div>
                <div style={PREVIEW_ROW_STYLE}>
                    <dt style={PREVIEW_TERM_STYLE}>{copy.roleLabel}</dt>
                    <dd style={PREVIEW_VALUE_STYLE}>
                        <SofaTag tier={roleTier}>{role}</SofaTag>
                    </dd>
                </div>
                <div style={PREVIEW_ROW_STYLE}>
                    <dt style={PREVIEW_TERM_STYLE}>{copy.invitationEmailLabel}</dt>
                    <dd style={PREVIEW_VALUE_STYLE}>{invitation.email}</dd>
                </div>
                <div style={PREVIEW_ROW_STYLE}>
                    <dt style={PREVIEW_TERM_STYLE}>{copy.expiresLabel}</dt>
                    <dd style={PREVIEW_VALUE_STYLE}>
                        {expiry === null ? copy.expiresUnknown : formatDateTime(expiry)}
                    </dd>
                </div>
            </dl>
            <FormAlert message={alert} />
            {signedIn && activeSession !== null ? (
                <>
                    <p className="poph-auth__switch" style={{ marginTop: 0, marginBottom: 16 }}>
                        {fill(copy.signedInAs, {
                            email: activeSession.user?.email || activeSession.user?.display_name || "",
                        })}
                    </p>
                    {pendingAuth !== null ? (
                        <SofaButton
                            type="button"
                            variant="primary"
                            fullWidth
                            loading={sending}
                            className="poph-auth__submit"
                            onClick={() => void retryJoin()}
                        >
                            {copy.retry}
                        </SofaButton>
                    ) : (
                        <SofaButton
                            type="button"
                            variant="primary"
                            fullWidth
                            loading={sending}
                            className="poph-auth__submit"
                            onClick={() => void submitSignedIn()}
                        >
                            {copy.acceptSubmit}
                        </SofaButton>
                    )}
                    <p className="poph-auth__switch">
                        <TextButton onClick={useAnotherAccount}>{copy.useAnotherAccount}</TextButton>
                    </p>
                </>
            ) : mode === "signin" ? (
                <>
                    <form className="poph-auth__form" onSubmit={submitSignIn} noValidate>
                        <div className="poph-auth__fields">
                            <SofaField
                                label={copy.emailFieldLabel}
                                htmlFor={FIELD_IDS.email}
                                error={fieldError("email")}
                            >
                                {(control) => (
                                    <SofaInput
                                        {...controlProps(control)}
                                        type="email"
                                        inputMode="email"
                                        value={email}
                                        autoComplete="username"
                                        autoFocus
                                        spellCheck={false}
                                        placeholder={copy.emailPlaceholder}
                                        onChange={(event) => {
                                            setEmail(event.target.value);
                                            clearField("email");
                                        }}
                                    />
                                )}
                            </SofaField>
                            <SofaField
                                label={copy.passwordLabel}
                                htmlFor={FIELD_IDS.password}
                                error={fieldError("password")}
                            >
                                {(control) => (
                                    <SecretInput
                                        control={control}
                                        value={password}
                                        onChange={(value) => {
                                            setPassword(value);
                                            clearField("password");
                                        }}
                                        autoComplete="current-password"
                                        placeholder={copy.passwordPlaceholder}
                                        showLabel={copy.showPassword}
                                        hideLabel={copy.hidePassword}
                                    />
                                )}
                            </SofaField>
                            {needsTotp && (
                                <SofaField
                                    label={copy.totpLabel}
                                    hint={copy.totpHint}
                                    htmlFor={FIELD_IDS.totp}
                                    error={fieldError("totp")}
                                >
                                    {(control) => (
                                        <SofaInput
                                            {...controlProps(control)}
                                            value={totp}
                                            inputMode="numeric"
                                            autoComplete="one-time-code"
                                            maxLength={10}
                                            onChange={(event) => {
                                                setTotp(event.target.value);
                                                clearField("totp");
                                            }}
                                        />
                                    )}
                                </SofaField>
                            )}
                        </div>
                        <SofaButton
                            type="submit"
                            variant="primary"
                            fullWidth
                            loading={sending}
                            className="poph-auth__submit"
                        >
                            {copy.signInSubmit}
                        </SofaButton>
                    </form>
                    <p className="poph-auth__switch">
                        {copy.noAccount}{" "}
                        <TextButton onClick={switchToCreate}>{copy.createAccountLink}</TextButton>
                    </p>
                </>
            ) : (
                <>
                    <form className="poph-auth__form" onSubmit={submitCreate} noValidate>
                        <div className="poph-auth__fields">
                            <SofaField
                                label={copy.nameLabel}
                                htmlFor={FIELD_IDS.name}
                                error={fieldError("name")}
                            >
                                {(control) => (
                                    <SofaInput
                                        {...controlProps(control)}
                                        value={name}
                                        autoComplete="name"
                                        autoFocus
                                        maxLength={120}
                                        placeholder={copy.namePlaceholder}
                                        onChange={(event) => {
                                            setName(event.target.value);
                                            clearField("name");
                                        }}
                                    />
                                )}
                            </SofaField>
                            <div
                                className="poph-auth__hint-more"
                                style={hintMore(copy.passwordHint)}
                            >
                                <SofaField
                                    label={copy.passwordLabel}
                                    hint={copy.passwordHint}
                                    htmlFor={FIELD_IDS.password}
                                    error={fieldError("password")}
                                >
                                    {(control) => (
                                        <SecretInput
                                            control={control}
                                            value={password}
                                            onChange={(value) => {
                                                setPassword(value);
                                                clearField("password");
                                            }}
                                            autoComplete="new-password"
                                            placeholder={copy.passwordPlaceholder}
                                            showLabel={copy.showPassword}
                                            hideLabel={copy.hidePassword}
                                        />
                                    )}
                                </SofaField>
                            </div>
                            <SofaField
                                label={copy.confirmLabel}
                                htmlFor={FIELD_IDS.confirm}
                                error={fieldError("confirm")}
                            >
                                {(control) => (
                                    <SecretInput
                                        control={control}
                                        value={confirm}
                                        onChange={(value) => {
                                            setConfirm(value);
                                            clearField("confirm");
                                        }}
                                        autoComplete="new-password"
                                        placeholder={copy.confirmPlaceholder}
                                        showLabel={copy.showPassword}
                                        hideLabel={copy.hidePassword}
                                    />
                                )}
                            </SofaField>
                        </div>
                        <SofaButton
                            type="submit"
                            variant="primary"
                            fullWidth
                            loading={sending}
                            className="poph-auth__submit"
                        >
                            {copy.createSubmit}
                        </SofaButton>
                    </form>
                    <p className="poph-auth__switch">
                        {copy.alreadyHaveAccount}{" "}
                        <TextButton onClick={switchToSignIn}>{copy.signInLink}</TextButton>
                    </p>
                </>
            )}
        </InvitationCard>
    );
}
