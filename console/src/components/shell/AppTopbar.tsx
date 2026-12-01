export type AppTopbarProps = {
    orgs: { id: string; name: string }[];
    orgId: string;
    orgName: string;
    onOpenShortcuts: () => void;
};

export function AppTopbar({ orgName }: AppTopbarProps) {
    return (
        <header className="poph-topbar-shell">
            <span>POP HARNESS</span>
            <span>{orgName}</span>
        </header>
    );
}
