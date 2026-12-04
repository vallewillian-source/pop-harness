
import { translate } from "../i18n";

export type OrgBuscavel = { id: string; name: string; slug: string };

export const GROUPS_SEARCH = ["orgs", "screens", "commands"] as const;
export type GroupSearch = (typeof GROUPS_SEARCH)[number];

export const SEARCH_GROUP_KEYS: Record<
    GroupSearch,
    "shell.searchGroupOrgs" | "shell.searchGroupScreens" | "shell.searchGroupCommands"
> = {
    orgs: "shell.searchGroupOrgs",
    screens: "shell.searchGroupScreens",
    commands: "shell.searchGroupCommands",
};

export type ScreenSearchable = { label: string; path: string; keywords?: string[] };

export type CommandSearchable = { text: string; description: string };

export type OptionSearch = {
    key: string;
    group: GroupSearch;
    label: string;
    detail?: string;
    destination: { kind: "caminho"; path: string } | { kind: "comando"; text: string };
};

export function pophCommands(): CommandSearchable[] {
    return [
        { text: "poph serve", description: translate("shell.cmdServeDesc") },
        { text: "poph org list", description: translate("shell.cmdOrgListDesc") },
        {
            text: translate("shell.cmdOrgCreate"),
            description: translate("shell.cmdOrgCreateDesc"),
        },
        { text: "poph doctor", description: translate("shell.cmdDoctorDesc") },
    ];
}

export function normaliseSearch(text: string): string {
    return text
        .normalize("NFD")
        .replace(/[\u0300-\u036f]/g, "")
        .toLowerCase()
        .trim();
}

export function filterOrgs<T extends OrgBuscavel>(orgs: T[], term: string): T[] {
    const target = normaliseSearch(term);
    if (target === "") return [];
    return orgs.filter(
        (org) =>
            normaliseSearch(org.name).includes(target) || normaliseSearch(org.slug).includes(target),
    );
}

export function searchEverything(
    term: string,
    orgs: OrgBuscavel[],
    screens: ScreenSearchable[],
    commands: CommandSearchable[] = pophCommands(),
): OptionSearch[] {
    const target = normaliseSearch(term);
    if (target === "") return [];
    const home = (...texts: string[]) =>
        texts.some((text) => normaliseSearch(text).includes(target));

    const options: OptionSearch[] = [];
    for (const org of filterOrgs(orgs, term)) {
        options.push({
            key: `org-${org.id}`,
            group: "orgs",
            label: org.name,
            detail: org.slug,
            destination: { kind: "caminho", path: `/orgs/${org.id}` },
        });
    }
    for (const view of screens) {
        if (!home(view.label, ...(view.keywords ?? []))) continue;
        options.push({
            key: `tela-${view.path}`,
            group: "screens",
            label: view.label,
            destination: { kind: "caminho", path: view.path },
        });
    }
    for (const command of commands) {
        if (!home(command.text, command.description)) continue;
        options.push({
            key: `comando-${command.text}`,
            group: "commands",
            label: command.text,
            detail: command.description,
            destination: { kind: "comando", text: command.text },
        });
    }
    return options;
}
