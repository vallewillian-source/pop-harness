import { Fragment, useState, type ChangeEvent, type CSSProperties, type MouseEvent, type ReactNode } from "react";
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
import { HARNESS_LOCKUP } from "../../ui/brand";
import { useUiConfig } from "../../ui/UiConfigProvider";
import { useTheme } from "../../ui/theme";
import "../../styles/auth.css";

const HARNESS_LOGO = HARNESS_LOCKUP;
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

const LEGAL_HREF = { terms: "#", privacy: "#" };

function BrandLogo({ source, alt, className }: { source: string; alt: string; className: string }) {
    if (source !== "") return <img className={className} src={source} alt={alt} />;
    return <ThemedImage source={HARNESS_LOGO} alt={alt} className={className} />;
}

function keepPage(event: MouseEvent<HTMLAnchorElement>): void {
    if (event.currentTarget.getAttribute("href") === "#") event.preventDefault();
}

export function TermsLink() {
    const { translate } = useI18n();
    return (
        <a href={LEGAL_HREF.terms} onClick={keepPage}>
            {translate("login.legalTerms")}
        </a>
    );
}

export function PrivacyLink() {
    const { translate } = useI18n();
    return (
        <a href={LEGAL_HREF.privacy} onClick={keepPage}>
            {translate("login.legalPrivacy")}
        </a>
    );
}

function Headline({ lead, tail }: { lead: string; tail: string }) {
    const lines = lead.split("\n");
    return (
        <p className="poph-auth__headline">
            {lines.map((line, index) => (
                <Fragment key={line}>
                    {index > 0 && <br />}
                    {line}
                </Fragment>
            ))}{" "}
            <span className="poph-auth__headline-tail">{tail}</span>
        </p>
    );
}

export function AccountLayout({ pitch, children }: { pitch: Pitch; children: ReactNode }) {
    const { translate } = useI18n();
    const config = useUiConfig();
    const copy = PITCH[pitch];
    const brand = config.product_name;
    return (
        <div className={`poph-auth poph-auth--account poph-auth--${pitch}`}>
            <aside className="poph-auth__brand">
                <BrandLogo source={config.logo_url} alt={brand} className="poph-auth__logo" />
                <div className="poph-auth__brand-body">
                    <Headline lead={translate(copy.lead)} tail={translate(copy.tail)} />
                    <p className="poph-auth__lede">{translate(copy.body)}</p>
                </div>
                <ThemedImage source={ILLUSTRATION} alt="" className="poph-auth__art-image" />
                <p className="poph-auth__perks">{translate("login.brandPerks")}</p>
            </aside>
            <main className="poph-auth__main">
                <div className="poph-auth__mobilebar">
                    <BrandLogo source={config.logo_url} alt={brand} className="poph-auth__compact-logo" />
                </div>
                {children}
                <footer className="poph-auth__legal">
                    <span>{translate("login.legalCompany")}</span>
                    <span>
                        <TermsLink /> · <PrivacyLink />
                    </span>
                </footer>
            </main>
            <header className="poph-auth__bar">
                <AuthPreferences />
            </header>
        </div>
    );
}

export function HarnessLayout({ children }: { children: ReactNode }) {
    const config = useUiConfig();
    return (
        <div className="poph-auth poph-auth--harness">
            <main className="poph-auth__main">
                <div className="poph-auth__top poph-auth__top--end">
                    <AuthPreferences />
                </div>
                <div className="poph-auth__center poph-auth__center--stack">
                    <BrandLogo
                        source={config.logo_url}
                        alt={config.product_name}
                        className="poph-auth__harness-logo"
                    />
                    {children}
                </div>
            </main>
        </div>
    );
}

export function AuthCard({ titleId, children }: { titleId: string; children: ReactNode }) {
    return (
        <section className="poph-auth__column" aria-labelledby={titleId}>
            <SofaCard padding="none" className="poph-auth__card">
                <div className="poph-auth__content">{children}</div>
            </SofaCard>
        </section>
    );
}

export function AuthCardHead({
    eyebrow,
    title,
    shortTitle,
    subtitle,
    titleId,
}: {
    eyebrow: string;
    title: string;
    shortTitle?: string;
    subtitle: string;
    titleId: string;
}) {
    return (
        <header className="poph-auth__head">
            <p className="poph-auth__eyebrow">{eyebrow}</p>
            <h1 id={titleId} className="poph-auth__title" aria-label={shortTitle === undefined ? undefined : title}>
                {shortTitle === undefined ? (
                    title
                ) : (
                    <>
                        <span className="poph-auth__title-full">{title}</span>
                        <span className="poph-auth__title-short">{shortTitle}</span>
                    </>
                )}
            </h1>
            <p className="poph-auth__subtitle">{subtitle}</p>
        </header>
    );
}

export function hintMore(text: string): CSSProperties {
    return { "--poph-hint-more": JSON.stringify(` ${text}`) } as CSSProperties;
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
                size={32}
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
