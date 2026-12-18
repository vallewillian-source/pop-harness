import { request } from "../../api/client";
import { comparePeopleByName } from "../../api/people";
import type { PeopleSource, Person } from "../registry";
import { actorIdForMember } from "./company/api";

export const DIRECTORY_PEOPLE_SOURCE_ID = "directory-team";

const TEAM_PATH = "/v1/directory/team";

type TeamPerson = {
    id?: unknown;
    name?: unknown;
};

function directoryActorId(personId: string): string {
    return personId.startsWith("user:") ? personId : actorIdForMember(personId);
}

export async function loadDirectoryPeople(): Promise<Person[]> {
    const snapshot = await request<{ people?: unknown } | null>(TEAM_PATH);
    const entries =
        snapshot !== null && snapshot !== undefined && Array.isArray(snapshot.people)
            ? snapshot.people
            : [];
    const people: Person[] = [];
    const seen = new Set<string>();
    for (const entry of entries) {
        if (entry === null || typeof entry !== "object") continue;
        const row = entry as TeamPerson;
        const id = typeof row.id === "string" ? row.id.trim() : "";
        if (id === "") continue;
        const actorId = directoryActorId(id);
        if (seen.has(actorId)) continue;
        seen.add(actorId);
        const rawName = typeof row.name === "string" ? row.name.trim() : "";
        people.push({ actorId, name: rawName !== "" ? rawName : id });
    }
    return people.sort(comparePeopleByName);
}

export const directoryPeopleSource: PeopleSource = {
    id: DIRECTORY_PEOPLE_SOURCE_ID,
    load: () => loadDirectoryPeople(),
};
