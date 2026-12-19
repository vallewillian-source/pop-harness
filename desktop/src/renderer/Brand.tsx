export function Brand({ logoDataUrl, productName }: { logoDataUrl: string | null; productName: string }) {
    if (logoDataUrl !== null && logoDataUrl !== "") {
        return <img className="local-brand__logo" src={logoDataUrl} alt={productName} />;
    }
    return <p className="local-brand__name">{productName}</p>;
}

export function AlertIcon() {
    return (
        <svg className="local-alert__icon" viewBox="0 0 16 16" fill="none" aria-hidden="true" focusable="false">
            <circle cx="8" cy="8" r="6.5" stroke="currentColor" strokeWidth="1.5" />
            <path d="M8 4.75V8.5" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
            <circle cx="8" cy="10.9" r="0.9" fill="currentColor" />
        </svg>
    );
}
