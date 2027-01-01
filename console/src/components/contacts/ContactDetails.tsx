import { useEffect, useId, useRef, useState } from "react";
import { Link } from "react-router-dom";
import {
    IconArrowLeft,
    IconCheck,
    IconCopy,
    IconChevronRight,
    IconMessage,
    SofaButton,
    SofaIconButton,
    SofaSkeleton,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import { getContact, refreshContact, type ContactDetail } from "../../api/contacts";
import { formatContactDateTime, formatContactPhone } from "../../contacts/contactFormat";
import { contactOrigin, summarizeOrigins } from "../../contacts/contactOrigin";
import { ContactOriginLabel } from "./ContactOriginLabel";
import { useI18n } from "../../i18n";
import { ContactAvatar } from "./ContactAvatar";
import {
    ContactDetailsBodySkeleton,
    ContactErrorState,
    ContactNotFoundState,
} from "./ContactStates";
import { ActiveContactModal } from "./activeContact";
import "../../styles/contacts.css";

export type ContactDetailsProps = {
    orgId: string;
    contactId: string;
    onBack?: () => void;
    canWrite?: boolean;
    canConfigureChannels?: boolean;
    currentActorId?: string | null;
    className?: string;
};

export type ContactAbout = {
    note: string;
    email: string;
    websites: string[];
    description: string;
};

export type TextSegment = {
    text: string;
    href: string | null;
};

function hasText(value: string | null | undefined): value is string {
    return typeof value === "string" && value.trim() !== "";
}

function asRecord(value: unknown): Record<string, unknown> | null {
    return typeof value === "object" && value !== null && !Array.isArray(value)
        ? (value as Record<string, unknown>)
        : null;
}

function textValue(value: unknown): string {
    return typeof value === "string" ? value.trim() : "";
}

export function readContactAbout(raw: unknown): ContactAbout {
    const about: ContactAbout = { note: "", email: "", websites: [], description: "" };
    const root = asRecord(raw);
    if (root === null) return about;
    about.note = textValue(root["about"]);
    const business = asRecord(root["business"]);
    if (business === null) return about;
    about.email = textValue(business["email"]);
    about.description = textValue(business["description"]);
    const websites = business["website"];
    if (typeof websites === "string") {
        const clean = websites.trim();
        if (clean !== "") about.websites.push(clean);
    } else if (Array.isArray(websites)) {
        for (const website of websites) {
            const clean = textValue(website);
            if (clean !== "" && about.websites.length < 3) about.websites.push(clean);
        }
    }
    return about;
}

export function safeHttpUrl(raw: string): string | null {
    const candidate = raw.trim();
    if (candidate === "") return null;
    try {
        const parsed = new URL(candidate);
        if (parsed.protocol === "http:" || parsed.protocol === "https:") return candidate;
    } catch {
        return null;
    }
    return null;
}

const URL_PATTERN = /https?:\/\/[^\s<>"']+/gi;
const TRAILING_PUNCTUATION = /[.,;:!?)\]}>"']+$/;

export function linkSegments(text: string): TextSegment[] {
    const segments: TextSegment[] = [];
    let cursor = 0;
    for (const match of text.matchAll(URL_PATTERN)) {
        const raw = match[0];
        const index = match.index ?? 0;
        if (index < cursor) continue;
        let candidate = raw;
        let trailing = "";
        const trailingMatch = TRAILING_PUNCTUATION.exec(candidate);
        if (trailingMatch !== null) {
            trailing = trailingMatch[0];
            candidate = candidate.slice(0, candidate.length - trailing.length);
        }
        const href = safeHttpUrl(candidate);
        if (index > cursor) segments.push({ text: text.slice(cursor, index), href: null });
        if (href === null) {
            segments.push({ text: raw, href: null });
        } else {
            segments.push({ text: candidate, href });
            if (trailing !== "") segments.push({ text: trailing, href: null });
        }
        cursor = index + raw.length;
    }
    if (cursor < text.length) segments.push({ text: text.slice(cursor), href: null });
    return segments;
}

export function ExternalText({ text }: { text: string }) {
    const segments = linkSegments(text);
    return (
        <>
            {segments.map((segment, index) =>
                segment.href === null ? (
                    <span key={index}>{segment.text}</span>
                ) : (
                    <a
                        key={index}
                        className="poph-contact-details__link"
                        href={segment.href}
                        target="_blank"
                        rel="noopener noreferrer"
                    >
                        {segment.text}
                    </a>
                ),
            )}
        </>
    );
}

function conversationStatusLabel(status: string, t: ReturnType<typeof useI18n>["translate"]): string {
    switch (status) {
        case "open":
            return t("contacts.conversationStatusOpen");
        case "transferred":
            return t("contacts.conversationStatusTransferred");
        case "closed":
            return t("contacts.conversationStatusClosed");
        default:
            return status;
    }
}

function BackButton({ onBack }: { onBack: () => void }) {
    const { translate: t } = useI18n();
    return (
        <div className="poph-contact-details__back">
            <SofaButton
                variant="subtle"
                size="sm"
                icon={<IconArrowLeft size={14} aria-hidden="true" />}
                onClick={onBack}
            >
                {t("contacts.back")}
            </SofaButton>
        </div>
    );
}

export function ContactDetails({
    orgId,
    contactId,
    onBack,
    canWrite = false,
    canConfigureChannels = false,
    currentActorId = null,
    className,
}: ContactDetailsProps) {
    const { translate: t, locale } = useI18n();
    const headingId = useId();
    const [detail, setDetail] = useState<ContactDetail | null>(null);
    const [status, setStatus] = useState<"loading" | "ready" | "error" | "notFound">("loading");
    const [reloadKey, setReloadKey] = useState(0);
    const [copied, setCopied] = useState(false);
    const [startOpen, setStartOpen] = useState(false);
    const copyTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

    useEffect(() => {
        let active = true;
        const controller = new AbortController();
        setStatus("loading");
        setDetail(null);
        setCopied(false);
        setStartOpen(false);
        getContact(orgId, contactId, { signal: controller.signal })
            .then((loaded) => {
                if (!active) return;
                setDetail(loaded);
                setStatus("ready");
                return refreshContact(orgId, contactId, { signal: controller.signal })
                    .then((updated) => {
                        if (active && updated !== undefined && updated !== null) setDetail(updated);
                    })
                    .catch((failure: unknown) => {
                        if (!active || controller.signal.aborted) return;
                        if (failure instanceof ApiError && failure.status === 404) {
                            setDetail(null);
                            setStatus("notFound");
                        }
                    });
            })
            .catch((failure: unknown) => {
                if (!active || controller.signal.aborted) return;
                if (failure instanceof ApiError && failure.status === 404) {
                    setStatus("notFound");
                    return;
                }
                setStatus("error");
            });
        return () => {
            active = false;
            controller.abort();
        };
    }, [orgId, contactId, reloadKey]);

    useEffect(
        () => () => {
            if (copyTimer.current !== undefined) globalThis.clearTimeout(copyTimer.current);
        },
        [],
    );

    const rootClass = ["poph-contact-details", className ?? ""].filter(Boolean).join(" ");

    async function copyPhone() {
        const raw = detail?.phone?.trim() ?? "";
        if (raw === "") return;
        if (typeof navigator === "undefined" || navigator.clipboard?.writeText === undefined) return;
        try {
            await navigator.clipboard.writeText(raw);
            setCopied(true);
            if (copyTimer.current !== undefined) globalThis.clearTimeout(copyTimer.current);
            copyTimer.current = globalThis.setTimeout(() => {
                copyTimer.current = undefined;
                setCopied(false);
            }, 1500);
        } catch {
            return;
        }
    }

    if (status === "loading") {
        return (
            <section className={rootClass} data-state="loading" aria-busy="true">
                <span className="poph-contact-states__visually-hidden" role="status">
                    {t("contacts.loadingDetails")}
                </span>
                <header className="poph-contact-details__top poph-contact-details__top--skeleton">
                    {onBack !== undefined && <BackButton onBack={onBack} />}
                    <div className="poph-contact-details__identity">
                        <SofaSkeleton width={56} height={56} radius="var(--poph-radius-avatar, 10px)" />
                        <div className="poph-contact-details__titles">
                            <SofaSkeleton width="72%" height={18} />
                            <SofaSkeleton width="55%" height={12} />
                        </div>
                        <SofaSkeleton width={130} height={32} radius="var(--pop-radius-md, 10px)" />
                    </div>
                </header>
                <div className="poph-contact-details__body">
                    <ContactDetailsBodySkeleton />
                </div>
            </section>
        );
    }

    if (status === "notFound") {
        return (
            <section className={rootClass} data-state="not-found">
                <ContactNotFoundState onBack={onBack} />
            </section>
        );
    }

    if (status === "error" || detail === null) {
        return (
            <section className={rootClass} data-state="error">
                {onBack !== undefined && <BackButton onBack={onBack} />}
                <ContactErrorState title={t("contacts.detailsError")} onRetry={() => setReloadKey((value) => value + 1)} />
            </section>
        );
    }

    const about = readContactAbout(detail.details);
    const hasAbout =
        about.note !== "" ||
        about.email !== "" ||
        about.websites.length > 0 ||
        about.description !== "";
    const rawPhone = detail.phone?.trim() ?? "";
    const phoneText = rawPhone === "" ? "" : formatContactPhone(rawPhone);
    const origins = detail.origins ?? [];
    const name = detail.name.trim() || t("contacts.unnamed");
    const conversations = (detail.conversations ?? []).slice(0, 5);
    const updated = formatContactDateTime(detail.updated_at, locale);

    return (
        <section className={rootClass} data-state="ready" aria-label={t("contacts.detailsTitle")}>
            <header className="poph-contact-details__top">
                {onBack !== undefined && <BackButton onBack={onBack} />}
                <div className="poph-contact-details__identity">
                    <ContactAvatar
                        orgId={orgId}
                        contactId={contactId}
                        name={name}
                        version={detail.avatar_version}
                        size={56}
                    />
                    <div className="poph-contact-details__titles">
                        <h2 className="poph-contact-details__name">{name}</h2>
                        {phoneText !== "" && (
                            <div className="poph-contact-details__phone">
                                <span className="poph-contact-details__phone-value">{phoneText}</span>
                                <SofaIconButton
                                    label={copied ? t("contacts.copied") : t("contacts.copyPhone")}
                                    size={28}
                                    onClick={() => void copyPhone()}
                                >
                                    {copied ? (
                                        <IconCheck size={14} aria-hidden="true" />
                                    ) : (
                                        <IconCopy size={14} aria-hidden="true" />
                                    )}
                                </SofaIconButton>
                                <span
                                    className="poph-contact-states__visually-hidden"
                                    role="status"
                                    aria-live="polite"
                                >
                                    {copied ? t("contacts.copied") : ""}
                                </span>
                            </div>
                        )}
                    </div>
                </div>
                {canWrite && (
                    <div className="poph-contact-details__actions" role="group" aria-label={t("contacts.contactActions")}>
                        <SofaButton
                            variant="primary"
                            size="md"
                            icon={<IconMessage size={14} aria-hidden="true" />}
                            onClick={() => setStartOpen(true)}
                        >
                            {t("contacts.newConversation")}
                        </SofaButton>
                    </div>
                )}
            </header>

            <div className="poph-contact-details__body">
                <section
                    className="poph-contact-details__section"
                    aria-labelledby={`${headingId}-channels`}
                >
                    <h3 className="poph-contact-details__section-title" id={`${headingId}-channels`}>
                        {t("contacts.origins")}
                    </h3>
                    {origins.length === 0 ? (
                        <p className="poph-contact-details__empty">{summarizeOrigins(origins, t).accessibilityLabel}</p>
                    ) : (
                        <ul className="poph-contact-details__channels">
                            {origins.map((origin, index) => (
                                <li
                                    className="poph-contact-details__channel"
                                    key={origin.integration_id ?? `removed-${index}`}
                                >
                                    <div className="poph-contact-details__channel-head">
                                        <ContactOriginLabel origin={origin} />
                                        {hasText(origin.name) && (
                                            <span className="poph-contact-details__channel-name">
                                                <span>{t("contacts.usedName")}:</span>{" "}
                                                <span>{origin.name}</span>
                                            </span>
                                        )}
                                    </div>
                                    <dl className="poph-contact-details__channel-dates">
                                        <div className="poph-contact-details__channel-date">
                                            <dt>{t("contacts.firstContact")}</dt>
                                            <dd>
                                                {formatContactDateTime(origin.first_contact_at, locale)}
                                            </dd>
                                        </div>
                                        <div className="poph-contact-details__channel-date">
                                            <dt>{t("contacts.lastContact")}</dt>
                                            <dd>
                                                {formatContactDateTime(origin.last_contact_at, locale)}
                                            </dd>
                                        </div>
                                    </dl>
                                </li>
                            ))}
                        </ul>
                    )}
                </section>

                {hasAbout && (
                    <section
                        className="poph-contact-details__section"
                        aria-labelledby={`${headingId}-about`}
                    >
                        <h3 className="poph-contact-details__section-title" id={`${headingId}-about`}>
                            {t("contacts.information")}
                        </h3>
                        <dl className="poph-contact-details__fields">
                            {about.note !== "" && (
                                <div className="poph-contact-details__field">
                                    <dt>{t("contacts.fieldNote")}</dt>
                                    <dd>
                                        <ExternalText text={about.note} />
                                    </dd>
                                </div>
                            )}
                            {about.email !== "" && (
                                <div className="poph-contact-details__field">
                                    <dt>{t("contacts.fieldEmail")}</dt>
                                    <dd>
                                        <ExternalText text={about.email} />
                                    </dd>
                                </div>
                            )}
                            {about.websites.length > 0 && (
                                <div className="poph-contact-details__field">
                                    <dt>{t("contacts.fieldWebsite")}</dt>
                                    <dd>
                                        {about.websites.map((website, index) => (
                                            <span
                                                className="poph-contact-details__website"
                                                key={`${website}-${index}`}
                                            >
                                                <ExternalText text={website} />
                                            </span>
                                        ))}
                                    </dd>
                                </div>
                            )}
                            {about.description !== "" && (
                                <div className="poph-contact-details__field">
                                    <dt>{t("contacts.fieldDescription")}</dt>
                                    <dd>
                                        <ExternalText text={about.description} />
                                    </dd>
                                </div>
                            )}
                        </dl>
                    </section>
                )}

                <section
                    className="poph-contact-details__section"
                    aria-labelledby={`${headingId}-conversations`}
                >
                    <h3 className="poph-contact-details__section-title" id={`${headingId}-conversations`}>
                        {t("contacts.recentConversations")}
                    </h3>
                    {conversations.length === 0 ? (
                        <p className="poph-contact-details__empty">{t("contacts.noConversations")}</p>
                    ) : (
                        <ul className="poph-contact-details__conversations">
                            {conversations.map((conversation) => {
                                const origin = origins.find(
                                    (item) => item.integration_id != null && item.integration_id === conversation.integration_id,
                                );
                                const channel = contactOrigin(origin ?? { kind: conversation.channel }, t).text;
                                const date = formatContactDateTime(conversation.last_message_at ?? conversation.created_at, locale);
                                const statusLabel = conversationStatusLabel(conversation.status, t);
                                return (
                                    <li key={conversation.id}>
                                        <Link
                                            className="poph-contact-details__conversation"
                                            aria-label={`${statusLabel} · ${t("contacts.openRecent", { channel, date })}`}
                                            to={`/orgs/${encodeURIComponent(orgId)}/inbox/${encodeURIComponent(
                                                conversation.id,
                                            )}`}
                                        >
                                            <span className="poph-contact-details__conversation-title">
                                                <span className="poph-contact-details__conversation-status">
                                                    {statusLabel}
                                                </span>
                                                <span className="poph-contact-details__conversation-channel">
                                                    {channel}
                                                </span>
                                            </span>
                                            <span className="poph-contact-details__conversation-date">{date}</span>
                                            <IconChevronRight size={16} aria-hidden="true" />
                                        </Link>
                                    </li>
                                );
                            })}
                        </ul>
                    )}
                </section>
            </div>

            <footer className="poph-contact-details__footer">
                {t("contacts.updatedAt", { date: updated })}
            </footer>

            <ActiveContactModal
                orgId={orgId}
                open={startOpen}
                onOpenChange={setStartOpen}
                initialContact={{
                    id: contactId,
                    name,
                    phone: detail.phone ?? null,
                    avatarUrl: null,
                }}
                canConfigureChannels={canConfigureChannels}
                currentActorId={currentActorId}
            />
        </section>
    );
}
