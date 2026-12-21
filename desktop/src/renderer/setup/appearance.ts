export function applyColorScheme(): void {
    if (typeof window.matchMedia !== "function") {
        document.documentElement.dataset.theme = "dark";
        return;
    }
    const query = window.matchMedia("(prefers-color-scheme: light)");
    const apply = (): void => {
        document.documentElement.dataset.theme = query.matches ? "light" : "dark";
    };
    apply();
    if (typeof query.addEventListener === "function") {
        query.addEventListener("change", apply);
    }
}
