import { createElement } from "react";
import type { Locale } from "../../i18n/types";
import { directoryAccept as enUSDirectoryAccept } from "../../i18n/en-US/directoryAccept";
import { directoryCompany as enUSDirectoryCompany } from "../../i18n/en-US/directoryCompany";
import { directoryTeam as enUSDirectoryTeam } from "../../i18n/en-US/directoryTeam";
import { directoryAccept as ptBRDirectoryAccept } from "../../i18n/pt-BR/directoryAccept";
import { directoryCompany as ptBRDirectoryCompany } from "../../i18n/pt-BR/directoryCompany";
import { directoryTeam as ptBRDirectoryTeam } from "../../i18n/pt-BR/directoryTeam";
import {
    createExtensionRegistry,
    type ExtensionRegistry,
    type ExtensionRegistryBuilder,
} from "../registry";
import { AcceptInvitationScreen } from "./accept/AcceptInvitationScreen";
import { directoryPeopleSource } from "./people";
import { DepartmentPeoplePicker } from "./team/DepartmentPeoplePicker";

export const DIRECTORY_INVITE_ROUTE = "/invite";
export const DIRECTORY_TEAM_SLOT_ID = "directory-people";

type DirectoryDictionaries = {
    company: Record<string, string>;
    accept: Record<string, string>;
    team: Record<string, string>;
};

export const DIRECTORY_DICTIONARIES: Record<Locale, DirectoryDictionaries> = {
    "en-US": {
        company: enUSDirectoryCompany,
        accept: enUSDirectoryAccept,
        team: enUSDirectoryTeam,
    },
    "pt-BR": {
        company: ptBRDirectoryCompany,
        accept: ptBRDirectoryAccept,
        team: ptBRDirectoryTeam,
    },
};

export function registerDirectoryExtension(
    builder: ExtensionRegistryBuilder,
    _locale: Locale,
): ExtensionRegistryBuilder {
    return builder
        .route({
            path: DIRECTORY_INVITE_ROUTE,
            element: createElement(AcceptInvitationScreen),
            public: true,
        })
        .teamSlot({
            id: DIRECTORY_TEAM_SLOT_ID,
            element: createElement(DepartmentPeoplePicker),
        })
        .peopleSource(directoryPeopleSource);
}

export function createDirectoryExtension(locale: Locale): ExtensionRegistry {
    return registerDirectoryExtension(createExtensionRegistry(), locale).build();
}
