export function trimTrailingSlash(value: string): string {
    let end = value.length;
    while (end > 0 && value[end - 1] === "/") {
        end -= 1;
    }
    return value.slice(0, end);
}

export function joinOrigin(path: string, origin: string): string {
    const base = trimTrailingSlash(origin);
    if (path.length === 0) {
        return base;
    }
    return base + (path.startsWith("/") ? path : "/" + path);
}
