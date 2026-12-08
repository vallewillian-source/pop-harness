import { useState, type FormEvent } from "react";
import { useNavigate } from "react-router-dom";
import { IconKey, SofaButton, SofaCard, SofaField } from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import { useI18n } from "../../i18n";
import type { TranslationKey } from "../../i18n/catalog";
import { resolveDefaultOrgPath, useSession } from "../../session/Session";
import { tokenPlaceholderKey } from "../../session/loginMode";
import { useUiConfig } from "../../ui/UiConfigProvider";
import { FormAlert, HarnessLayout, SecretInput, focusField } from "./AuthLayout";

function tokenFailure(error: unknown): { field: TranslationKey | null; banner: string | null } {
    if (!(error instanceof ApiError)) return { field: null, banner: null };
    if (error.noServer) return { field: null, banner: null };
    if (error.unauthorized) return { field: "login.invalidToken", banner: null };
    if (error.forbidden) return { field: "login.forbidden", banner: null };
    if (error.code === "empty_token") return { field: "login.emptyToken", banner: null };
    return { field: null, banner: error.message };
}

export function TokenLogin() {
    const { translate } = useI18n();
    const { signIn, expired, clearExpiryNotice, externalLoginFailed } = useSession();
    const config = useUiConfig();
    const navigate = useNavigate();
    const [token, setToken] = useState("");
    const [fieldError, setFieldError] = useState<string | undefined>(undefined);
    const [banner, setBanner] = useState<string | null>(null);
    const [sending, setSending] = useState(false);

    async function submit(event: FormEvent): Promise<void> {
        event.preventDefault();
        if (sending) return;
        setBanner(null);
        if (token.trim() === "") {
            setFieldError(translate("login.emptyToken"));
            focusField("poph-token");
            return;
        }
        setFieldError(undefined);
        setSending(true);
        try {
            const session = await signIn(token);
            clearExpiryNotice();
            navigate(resolveDefaultOrgPath(session.orgs), { replace: true });
        } catch (error) {
            if (error instanceof ApiError && error.noServer) {
                setBanner(translate("login.unreachableInstance", { origin: window.location.origin }));
            } else if (!(error instanceof ApiError)) {
                setBanner(translate("login.unexpectedError"));
            } else {
                const outcome = tokenFailure(error);
                setFieldError(outcome.field === null ? undefined : translate(outcome.field));
                setBanner(outcome.banner);
                if (outcome.field !== null) focusField("poph-token");
            }
        } finally {
            setSending(false);
        }
    }

    const notice = externalLoginFailed
        ? translate("login.externalLoginFailed")
        : expired
          ? translate("login.expiredBody")
          : null;

    return (
        <HarnessLayout>
            <section className="poph-auth__panel poph-auth__panel--narrow" aria-labelledby="poph-token-title">
                <SofaCard padding="none" className="poph-auth__card">
                    <div className="poph-auth__card-body">
                        <header className="poph-auth__head">
                            <h1 id="poph-token-title" className="poph-auth__title">
                                {translate("login.tokenScreenTitle")}
                            </h1>
                            <p className="poph-auth__subtitle">{translate("login.tokenScreenSubtitle")}</p>
                        </header>
                        {notice !== null && banner === null && <FormAlert tone="warn" message={notice} />}
                        <FormAlert message={banner} />
                        <form className="poph-auth__form" onSubmit={submit} noValidate>
                            <SofaField
                                label={translate("login.tokenInstallLabel")}
                                hint={translate("login.tokenInstallHint")}
                                htmlFor="poph-token"
                                error={fieldError}
                            >
                                {(control) => (
                                    <SecretInput
                                        control={control}
                                        value={token}
                                        onChange={setToken}
                                        autoComplete="off"
                                        autoFocus
                                        placeholder={translate(tokenPlaceholderKey(config.auth_mode))}
                                        showLabel={translate("login.showToken")}
                                        hideLabel={translate("login.hideToken")}
                                    />
                                )}
                            </SofaField>
                            <SofaButton
                                type="submit"
                                variant="primary"
                                fullWidth
                                loading={sending}
                                icon={<IconKey aria-hidden="true" />}
                            >
                                {translate("login.tokenSubmit")}
                            </SofaButton>
                        </form>
                    </div>
                </SofaCard>
            </section>
        </HarnessLayout>
    );
}
