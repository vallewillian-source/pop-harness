import { useId } from "react";
import { AMBER_BASE, AMBER_TOP, ICON_VIEW_BOX, INK, REST_BODY, iconFeatures } from "./geometry";

export type MascotIconProps = {
    size?: number;
    label?: string;
    className?: string;
};

export function MascotIcon({ size = 24, label, className }: MascotIconProps) {
    const paint = `mascot-icon-${useId()}`;
    const { eye, eyeY, mouth, stroke } = iconFeatures(size);
    return (
        <svg
            className={className}
            width={size}
            height={size}
            viewBox={ICON_VIEW_BOX}
            focusable="false"
            {...(label === undefined ? { "aria-hidden": true } : { role: "img", "aria-label": label })}
        >
            <defs>
                <linearGradient id={paint} gradientUnits="userSpaceOnUse" x1="0" y1="-80" x2="0" y2="93">
                    <stop offset="0" stopColor={AMBER_TOP} />
                    <stop offset="1" stopColor={AMBER_BASE} />
                </linearGradient>
            </defs>
            <path d={REST_BODY} fill={`url(#${paint})`} />
            <circle cx="-34" cy={eyeY} r={eye} fill={INK} />
            <circle cx="34" cy={eyeY} r={eye} fill={INK} />
            <path d={mouth} fill={INK} stroke={INK} strokeWidth={stroke} strokeLinecap="round" strokeLinejoin="round" />
        </svg>
    );
}
