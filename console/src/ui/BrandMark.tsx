import "./brand.css";

export type BrandMarkProps = {
    name: string;
    logoUrl?: string;
    className?: string;
    showMonogram?: boolean;
};

function classNames(base: string, extra?: string): string {
    return extra ? `${base} ${extra}` : base;
}

export function BrandMark({
    name,
    logoUrl = "",
    className,
    showMonogram = true,
}: BrandMarkProps) {
    if (logoUrl) {
        return (
            <img
                className={classNames("poph-brand__logo", className)}
                src={logoUrl}
                alt={name}
            />
        );
    }
    return (
        <span className={classNames("poph-brand", className)}>
            {showMonogram && (
                <span className="poph-brand__monogram" aria-hidden="true">
                    {name.charAt(0).toUpperCase()}
                </span>
            )}
            <span className="poph-brand__name">{name}</span>
        </span>
    );
}
