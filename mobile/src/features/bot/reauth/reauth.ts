import { reauthenticateHuman, reauthAuthTime } from "@console/session/human";

export async function verifyPassword(email: string, password: string): Promise<number | null> {
    const proof = await reauthenticateHuman(email.trim(), password, "elevated");
    return reauthAuthTime(proof.auth_time);
}
