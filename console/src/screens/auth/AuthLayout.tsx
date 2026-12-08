import { useState, type ChangeEvent, type ReactNode } from "react";
import {
    IconEye,
    IconEyeOff,
    SofaBanner,
    SofaCard,
    SofaIconButton,
    SofaInput,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { LanguageSwitcher } from "../../components/LanguageSwitcher";
import { IconMoon, IconSun } from "../../components/shell/icons";
import { useI18n } from "../../i18n";
import type { TranslationKey } from "../../i18n/catalog";
import { useTheme } from "../../ui/theme";
import { PRIVACY_URL, TERMS_URL } from "./authForm";
import "../../styles/auth.css";

const ATENDE_LOGO = { dark: "/brand/pop-atende-lockup-dark.svg", light: "/brand/pop-atende-lockup-light.svg" };
const HARNESS_LOGO = { dark: "/brand/pop-harness-lockup-dark.svg", light: "/brand/pop-harness-lockup-light.svg" };
const ILLUSTRATION = {
    dark: "/brand/auth-illustration-dark.png",
    light: "/brand/auth-illustration-light.png",
};

type ThemedSource = { dark: string; light: string };

export function ThemedImage({
    source,
    alt,
    className,
}: {
    source: ThemedSource;
    alt: string;
    className: string;
}) {
    const { theme } = useTheme();
    return <img className={className} src={theme === "light" ? source.light : source.dark} alt={alt} />;
}

export function AuthPreferences() {
    const { translate } = useI18n();
    const { theme, toggleTheme } = useTheme();
    const label = theme === "dark" ? translate("login.themeToLight") : translate("login.themeToDark");
    return (
        <div className="poph-auth__prefs" role="group" aria-label={translate("login.preferencesLabel")}>
            <LanguageSwitcher />
            <SofaIconButton label={label} title={label} size={28} type="button" onClick={toggleTheme}>
                {theme === "dark" ? <IconSun aria-hidden="true" /> : <IconMoon aria-hidden="true" />}
            </SofaIconButton>
        </div>
    );
}

export type Pitch = "login" | "signup";

const PITCH: Record<Pitch, { lead: TranslationKey; tail: TranslationKey; body: TranslationKey }> = {
    login: {
        lead: "login.brandLoginTitleLead",
        tail: "login.brandLoginTitleTail",
        body: "login.brandLoginBody",
    },
    signup: {
        lead: "login.brandSignupTitleLead",
        tail: "login.brandSignupTitleTail",
        body: "login.brandSignupBody",
    },
};

function NewTabLink({ href, children }: { href: string; children: ReactNode }) {
    const { translate } = useI18n();
    return (
        <a href={href} target="_blank" rel="noreferrer">
            {children}
            <span className="poph-auth__hidden"> {translate("login.opensInNewTab")}</span>
        </a>
    );
}

export function LegalLinks() {
    const { translate } = useI18n();
    return (
        <>
            <NewTabLink href={TERMS_URL}>{translate("login.legalTerms")}</NewTabLink>
            <span aria-hidden="true"> · </span>
            <NewTabLink href={PRIVACY_URL}>{translate("login.legalPrivacy")}</NewTabLink>
        </>
    );
}

export function TermsLink() {
    const { translate } = useI18n();
    return <NewTabLink href={TERMS_URL}>{translate("login.legalTerms")}</NewTabLink>;
}

export function PrivacyLink() {
    const { translate } = useI18n();
    return <NewTabLink href={PRIVACY_URL}>{translate("login.legalPrivacy")}</NewTabLink>;
}

export function AccountLayout({ pitch, children }: { pitch: Pitch; children: ReactNode }) {
    const { translate } = useI18n();
    const copy = PITCH[pitch];
    const brand = translate("login.brandName");
    return (
        <div className="poph-auth poph-auth--account">
            <main className="poph-auth__main">
                <div className="poph-auth__top">
                    <ThemedImage source={ATENDE_LOGO} alt={brand} className="poph-auth__compact-logo" />
                    <AuthPreferences />
                </div>
                <div className="poph-auth__center">{children}</div>
                <footer className="poph-auth__legal">
                    <span>{translate("login.legalCompany")}</span>
                    <nav aria-label={translate("login.legalLabel")} className="poph-auth__legal-links">
                        <LegalLinks />
                    </nav>
                </footer>
            </main>
            <aside className="poph-auth__brand">
                <ThemedImage source={ATENDE_LOGO} alt={brand} className="poph-auth__logo" />
                <div className="poph-auth__pitch">
                    <p className="poph-auth__headline">
                        {translate(copy.lead)}{" "}
                        <span className="poph-auth__headline-tail">{translate(copy.tail)}</span>
                    </p>
                    <p className="poph-auth__lede">{translate(copy.body)}</p>
                </div>
                <div className="poph-auth__art">
                    <ThemedImage source={ILLUSTRATION} alt="" className="poph-auth__art-image" />
                </div>
                <p className="poph-auth__perks">{translate("login.brandPerks")}</p>
            </aside>
        </div>
    );
}

export function HarnessLayout({ children }: { children: ReactNode }) {
    return (
        <div className="poph-auth poph-auth--harness">
            <main className="poph-auth__main">
                <div className="poph-auth__top poph-auth__top--end">
                    <AuthPreferences />
                </div>
                <div className="poph-auth__center poph-auth__center--stack">
                    <ThemedImage source={HARNESS_LOGO} alt="POP Harness" className="poph-auth__harness-logo" />
                    {children}
                </div>
            </main>
        </div>
    );
}

export function AuthCard({ titleId, children }: { titleId: string; children: ReactNode }) {
    return (
        <section className="poph-auth__panel" aria-labelledby={titleId}>
            <SofaCard padding="none" className="poph-auth__card">
                <div className="poph-auth__card-body">{children}</div>
            </SofaCard>
        </section>
    );
}

export function AuthCardHead({
    eyebrow,
    title,
    subtitle,
    titleId,
}: {
    eyebrow: string;
    title: string;
    subtitle: string;
    titleId: string;
}) {
    return (
        <header className="poph-auth__head">
            <p className="poph-auth__eyebrow">{eyebrow}</p>
            <h1 id={titleId} className="poph-auth__title">
                {title}
            </h1>
            <p className="poph-auth__subtitle">{subtitle}</p>
        </header>
    );
}

export function controlProps(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

export function SecretInput({
    control,
    value,
    onChange,
    placeholder,
    autoComplete,
    showLabel,
    hideLabel,
    autoFocus,
}: {
    control: SofaFieldControlProps;
    value: string;
    onChange: (value: string) => void;
    placeholder: string;
    autoComplete: string;
    showLabel: string;
    hideLabel: string;
    autoFocus?: boolean;
}) {
    const [visible, setVisible] = useState(false);
    return (
        <div className="poph-auth__secret">
            <SofaInput
                {...controlProps(control)}
                type={visible ? "text" : "password"}
                value={value}
                autoComplete={autoComplete}
                autoFocus={autoFocus}
                spellCheck={false}
                placeholder={placeholder}
                onChange={(event: ChangeEvent<HTMLInputElement>) => onChange(event.target.value)}
            />
            <SofaIconButton
                className="poph-auth__reveal"
                label={visible ? hideLabel : showLabel}
                aria-pressed={visible}
                size={28}
                type="button"
                onClick={() => setVisible((current) => !current)}
            >
                {visible ? <IconEyeOff aria-hidden="true" /> : <IconEye aria-hidden="true" />}
            </SofaIconButton>
        </div>
    );
}

export function FormAlert({
    message,
    tone = "danger",
}: {
    message: string | null;
    tone?: "danger" | "warn" | "info";
}) {
    return (
        <div className="poph-auth__alert" role="alert">
            {message !== null && <SofaBanner tone={tone}>{message}</SofaBanner>}
        </div>
    );
}

export function focusField(id: string): void {
    window.requestAnimationFrame(() => document.getElementById(id)?.focus());
}
