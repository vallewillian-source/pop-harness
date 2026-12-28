import { useId } from "react";
import { AMBER_BASE, AMBER_TOP, INK, REST_BODY } from "./geometry";

export type MascotIconProps = {
    size?: number;
    label?: string;
    className?: string;
};

type Features = { eye: number; eyeY: number; mouth: string; stroke: number };

const REGULAR: Features = {
    eye: 9.5,
    eyeY: -14,
    mouth: "M-30 16C-18 40 18 40 30 16C18 40 -18 40 -30 16Z",
    stroke: 10,
};

const SMALL: Features = {
    eye: 12.5,
    eyeY: -15,
    mouth: "M-31 15C-19 41 19 41 31 15C19 41 -19 41 -31 15Z",
    stroke: 13.5,
};

const TINY: Features = {
    eye: 15.5,
    eyeY: -16,
    mouth: "M-32 15C-20 43 20 43 32 15C20 43 -20 43 -32 15Z",
    stroke: 17,
};

function featuresFor(size: number): Features {
    if (size <= 20) return TINY;
    return size <= 28 ? SMALL : REGULAR;
}

export function MascotIcon({ size = 24, label, className }: MascotIconProps) {
    const paint = useId();
    const { eye, eyeY, mouth, stroke } = featuresFor(size);
    return (
        <svg
            className={className}
            width={size}
            height={size}
            viewBox="-105.5 -99.5 212 212"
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
