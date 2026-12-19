import { app } from "electron";

async function start(): Promise<void> {
    await app.whenReady();
}

void start();
