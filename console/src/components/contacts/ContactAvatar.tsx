import { useEffect, useState } from "react";
import { useAvatarSource } from "../../hooks/useAvatarSource";
import "../../styles/contacts.css";

export type ContactAvatarProps = {
    orgId: string;
    contactId: string;
    name: string;
    version?: string | null;
    size?: number;
    className?: string;
};

export function contactInitials(name: string): string {
    const parts = name.trim().split(/\s+/).filter(Boolean);
    const first = parts[0];
    if (first === undefined) return "?";
    if (parts.length === 1) return first.slice(0, 1).toUpperCase();
    const last = parts[parts.length - 1] ?? first;
    return `${first.slice(0, 1)}${last.slice(0, 1)}`.toUpperCase();
}

function initialsSize(size: number): number {
    if (size >= 56) return 24;
    if (size >= 40) return 15;
    return 12;
}

export function ContactAvatar({
    orgId,
    contactId,
    name,
    version,
    size = 36,
    className,
}: ContactAvatarProps) {
    const source = useAvatarSource({ orgId, contactId, version });
    const [failed, setFailed] = useState(false);

    useEffect(() => {
        setFailed(false);
    }, [source]);

    const showImage = source !== null && !failed;
    const classes = ["poph-contact-avatar", className ?? ""].filter(Boolean).join(" ");

    return (
        <span
            className={classes}
            data-size={size}
            data-has-image={showImage ? "true" : "false"}
            style={{ width: size, height: size }}
            title={name}
        >
            {showImage ? (
                <img
                    className="poph-contact-avatar__image"
                    src={source}
                    alt=""
                    onError={() => setFailed(true)}
                />
            ) : (
                <span
                    className="poph-contact-avatar__initials"
                    style={{ fontSize: initialsSize(size) }}
                    aria-hidden="true"
                >
                    {contactInitials(name)}
                </span>
            )}
        </span>
    );
}
