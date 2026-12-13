import { useMemo, useState, type FormEvent } from "react";
import { Link, useNavigate, useSearchParams } from "react-router-dom";
import { SofaButton, SofaCheckbox, SofaField, SofaInput } from "@sofacoding/sofa-ui";
import { useUiConfig } from "../../ui/UiConfigProvider";
import { useI18n } from "../../i18n";
import type { TranslationKey } from "../../i18n/catalog";
import { resolveDefaultOrgPath, useSession } from "../../session/Session";
import {
    AccountLayout,
    AuthCard,
    AuthCardHead,
    FormAlert,
    PrivacyLink,
    SecretInput,
    TermsLink,
    controlProps,
    focusField,
    hintMore,
} from "./AuthLayout";
import {
    SIGNUP_ORDER,
    firstInvalid,
    signupFailure,
    validateSignup,
    type FieldErrors,
    type SignupField,
    type SignupValues,
} from "./authForm";
import {
    signupPlanFromSearch,
    type BillingCycle,
    type SitePlan,
} from "./plans";

const PLAN_NAME_KEYS: Record<SitePlan, TranslationKey> = {
    inicial: "login.planEyebrow",
    expansao: "login.planExpansaoEyebrow",
    operacoes: "login.planOperacoesEyebrow",
};

const PLAN_PRICE_KEYS: Record<SitePlan, Record<BillingCycle, TranslationKey>> = {
    inicial: { mensal: "login.planPrice", anual: "login.planPriceInicialAnnual" },
    expansao: {
        mensal: "login.planPriceExpansaoMonthly",
        anual: "login.planPriceExpansaoAnnual",
    },
    operacoes: {
        mensal: "login.planPriceOperacoesMonthly",
        anual: "login.planPriceOperacoesAnnual",
    },
};

const FIELD_IDS: Record<SignupField, string> = {
    orgName: "poph-signup-org",
    name: "poph-signup-name",
    email: "poph-signup-email",
    password: "poph-signup-password",
    confirm: "poph-signup-confirm",
    terms: "poph-signup-terms",
};

const EMPTY: SignupValues = {
    orgName: "",
    name: "",
    email: "",
    password: "",
    confirm: "",
    terms: false,
};

export function AccountSignup() {
    const { translate } = useI18n();
    const uiConfig = useUiConfig();
    const { signUp } = useSession();
    const navigate = useNavigate();
    const [searchParams] = useSearchParams();
    const selection = useMemo(() => signupPlanFromSearch(searchParams), [searchParams]);
    const [values, setValues] = useState<SignupValues>(EMPTY);
    const [fields, setFields] = useState<FieldErrors<SignupField>>({});
    const [banner, setBanner] = useState<string | null>(null);
    const [sending, setSending] = useState(false);

    function change<Field extends SignupField>(field: Field, value: SignupValues[Field]): void {
        setValues((current) => ({ ...current, [field]: value }));
        if (fields[field] !== undefined) {
            setFields((current) => {
                const next = { ...current };
                delete next[field];
                return next;
            });
        }
    }

    function fieldError(field: SignupField): string | undefined {
        const key = fields[field];
        return key === undefined ? undefined : translate(key);
    }

    async function submit(event: FormEvent): Promise<void> {
        event.preventDefault();
        if (sending) return;
        const local = validateSignup(values);
        setFields(local);
        setBanner(null);
        const invalid = firstInvalid(SIGNUP_ORDER, local);
        if (invalid !== null) {
            setBanner(translate("login.signupFieldsTitle"));
            focusField(FIELD_IDS[invalid]);
            return;
        }
        setSending(true);
        try {
            const session = await signUp({
                organization_name: values.orgName.trim(),
                display_name: values.name.trim(),
                email: values.email.trim(),
                password: values.password,
                accept_terms: values.terms,
                plan_key: selection.planKey,
                billing_cycle: selection.billingCycle,
            });
            navigate(resolveDefaultOrgPath(session.orgs), { replace: true });
        } catch (error) {
            const outcome = signupFailure(error);
            setFields(outcome.fields);
            setBanner(outcome.banner === null ? null : translate(outcome.banner));
            const target = firstInvalid(SIGNUP_ORDER, outcome.fields);
            if (target !== null) focusField(FIELD_IDS[target]);
        } finally {
            setSending(false);
        }
    }

    const termsError = fieldError("terms");

    return (
        <AccountLayout pitch="signup">
            <AuthCard titleId="poph-signup-title">
                <AuthCardHead
                    titleId="poph-signup-title"
                    eyebrow={translate("login.signupEyebrow")}
                    title={translate("login.signupTitle")}
                    subtitle={translate("login.signupSubtitle")}
                />
                <div className="poph-auth__plan" role="note">
                    <div className="poph-auth__plan-text">
                        <span className="poph-auth__plan-name">
                            {translate(PLAN_NAME_KEYS[selection.plan])}
                        </span>
                        <div className="poph-auth__plan-price">
                            {translate(PLAN_PRICE_KEYS[selection.plan][selection.cycle])}
                        </div>
                    </div>
                    {uiConfig.plans_url !== "" && (
                        <a className="poph-auth__plan-change" href={uiConfig.plans_url}>
                            {translate("login.changePlan")}
                        </a>
                    )}
                </div>
                <FormAlert message={banner} />
                <form className="poph-auth__form" onSubmit={submit} noValidate>
                    <div className="poph-auth__group" role="group" aria-labelledby="poph-signup-company">
                        <div id="poph-signup-company" className="poph-auth__group-title">
                            {translate("login.sectionCompany")}
                        </div>
                        <SofaField
                            label={translate("login.orgNameLabel")}
                            htmlFor={FIELD_IDS.orgName}
                            error={fieldError("orgName")}
                        >
                            {(control) => (
                                <SofaInput
                                    {...controlProps(control)}
                                    value={values.orgName}
                                    autoComplete="organization"
                                    autoFocus
                                    maxLength={120}
                                    placeholder={translate("login.orgNamePlaceholder")}
                                    onChange={(event) => change("orgName", event.target.value)}
                                />
                            )}
                        </SofaField>
                    </div>
                    <div className="poph-auth__group poph-auth__group--access" role="group" aria-labelledby="poph-signup-access">
                        <div id="poph-signup-access" className="poph-auth__group-title">
                            {translate("login.sectionAccess")}
                        </div>
                        <SofaField
                            label={translate("login.nameLabel")}
                            htmlFor={FIELD_IDS.name}
                            error={fieldError("name")}
                        >
                            {(control) => (
                                <SofaInput
                                    {...controlProps(control)}
                                    value={values.name}
                                    autoComplete="name"
                                    maxLength={120}
                                    placeholder={translate("login.namePlaceholder")}
                                    onChange={(event) => change("name", event.target.value)}
                                />
                            )}
                        </SofaField>
                        <SofaField
                            label={translate("login.emailLabel")}
                            className="poph-auth__field--email"
                            hint={translate("login.emailHint")}
                            htmlFor={FIELD_IDS.email}
                            error={fieldError("email")}
                        >
                            {(control) => (
                                <SofaInput
                                    {...controlProps(control)}
                                    type="email"
                                    inputMode="email"
                                    value={values.email}
                                    autoComplete="email"
                                    spellCheck={false}
                                    placeholder={translate("login.signupEmailPlaceholder")}
                                    onChange={(event) => change("email", event.target.value)}
                                />
                            )}
                        </SofaField>
                        <div className="poph-auth__hint-more" style={hintMore(translate("login.passwordHintMore"))}>
                            <SofaField
                                label={translate("login.passwordLabel")}
                                hint={translate("login.passwordHint")}
                                htmlFor={FIELD_IDS.password}
                                error={fieldError("password")}
                            >
                                {(control) => (
                                    <SecretInput
                                        control={control}
                                        value={values.password}
                                        onChange={(value) => change("password", value)}
                                        autoComplete="new-password"
                                        placeholder={translate("login.signupPasswordPlaceholder")}
                                        showLabel={translate("login.showPassword")}
                                        hideLabel={translate("login.hidePassword")}
                                    />
                                )}
                            </SofaField>
                        </div>
                        <SofaField
                            label={translate("login.confirmLabel")}
                            htmlFor={FIELD_IDS.confirm}
                            error={fieldError("confirm")}
                        >
                            {(control) => (
                                <SecretInput
                                    control={control}
                                    value={values.confirm}
                                    onChange={(value) => change("confirm", value)}
                                    autoComplete="new-password"
                                    placeholder={translate("login.confirmPlaceholder")}
                                    showLabel={translate("login.showConfirm")}
                                    hideLabel={translate("login.hideConfirm")}
                                />
                            )}
                        </SofaField>
                    </div>
                    <div className="poph-auth__terms">
                        <SofaCheckbox
                            id={FIELD_IDS.terms}
                            checked={values.terms}
                            error={termsError !== undefined}
                            aria-describedby={termsError !== undefined ? "poph-signup-terms-error" : undefined}
                            onChange={(event) => change("terms", event.target.checked)}
                            label={
                                <>
                                    {translate("login.termsLead")} <TermsLink /> {translate("login.termsJoin")}{" "}
                                    <PrivacyLink />.
                                </>
                            }
                        />
                        {termsError !== undefined && (
                            <p id="poph-signup-terms-error" className="poph-auth__terms-error">
                                {termsError}
                            </p>
                        )}
                    </div>
                    <SofaButton
                        type="submit"
                        variant="primary"
                        fullWidth
                        loading={sending}
                        className="poph-auth__submit"
                    >
                        {translate("login.signupSubmit")}
                    </SofaButton>
                </form>
                <p className="poph-auth__switch">
                    {translate("login.haveAccount")} <Link to="/login">{translate("login.signInLink")}</Link>
                </p>
            </AuthCard>
        </AccountLayout>
    );
}
