import { useState, type FormEvent } from "react";
import { Link, useNavigate } from "react-router-dom";
import { SofaButton, SofaCheckbox, SofaField, SofaInput } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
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
} from "./AuthLayout";
import {
    PLANS_URL,
    SIGNUP_ORDER,
    SIGNUP_PLAN,
    firstInvalid,
    signupFailure,
    validateSignup,
    type FieldErrors,
    type SignupField,
    type SignupValues,
} from "./authForm";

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
    const { signUp } = useSession();
    const navigate = useNavigate();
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
                plan_key: SIGNUP_PLAN,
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
                        <p className="poph-auth__plan-name">{translate("login.planEyebrow")}</p>
                        <p className="poph-auth__plan-price">{translate("login.planPrice")}</p>
                    </div>
                    <a
                        className="poph-auth__plan-change"
                        href={PLANS_URL}
                        target="_blank"
                        rel="noreferrer"
                        aria-label={translate("login.planChangeLabel")}
                    >
                        {translate("login.planChange")}
                    </a>
                </div>
                <FormAlert message={banner} />
                <form className="poph-auth__form" onSubmit={submit} noValidate>
                    <fieldset className="poph-auth__group">
                        <legend className="poph-auth__group-title">{translate("login.sectionCompany")}</legend>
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
                    </fieldset>
                    <fieldset className="poph-auth__group">
                        <legend className="poph-auth__group-title">{translate("login.sectionAccess")}</legend>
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
                    </fieldset>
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
                    <SofaButton type="submit" variant="primary" fullWidth loading={sending}>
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
