export const spacing = {
    micro: 2,
    xs: 4,
    sm: 6,
    md: 8,
    lg: 12,
    xl: 16,
    xxl: 22,
    xxxl: 28,
} as const;

export const radii = {
    card: 14,
    button: 10,
    avatar: 10,
    avatarSm: 8,
    item: 8,
    control: 6,
    chip: 4,
    full: 9999,
} as const;

export const sizes = {
    minTapTarget: 44,
    topbarHeight: 56,
} as const;

export type Spacing = typeof spacing;
export type Radii = typeof radii;
