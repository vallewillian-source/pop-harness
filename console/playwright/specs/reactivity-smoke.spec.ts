import { expect, test } from "../fixtures/reactivity";

test("[RCV-SMOKE] reactivity world boots, an inbound reaches A's list live and the recorder sees message.created @reactivity", async ({
    world,
    actors,
}) => {
    const operator = actors.a;
    const recorder = await operator.createRecorder();
    await operator.gotoInbox();
    await expect(operator.ui.listRegion()).toBeVisible({ timeout: 30_000 });
    const contact = world.contact("c1");
    const text = `Reactivity smoke inbound ${world.suffix}`;
    const sent = await world.inbound("w1", contact, { text });
    await expect(operator.ui.row(contact.name)).toBeVisible({ timeout: 5_000 });
    await expect(operator.ui.rowName(contact.name)).toHaveText(contact.name, {
        timeout: 5_000,
    });
    await expect(operator.ui.rowPreview(contact.name)).toContainText(text, {
        timeout: 5_000,
    });
    const event = await recorder.waitFor(
        "message.created",
        (candidate) => candidate.payload.direction === "in",
        5_000,
    );
    expect(event.kind).toBe("message.created");
    expect(event.payload.direction).toBe("in");
    expect(typeof event.payload.message_id).toBe("string");
    expect(typeof event.conversation_id).toBe("string");
    const conversation = await world.findConversation(contact, { line: "w1" });
    expect(conversation).not.toBeNull();
    expect(event.conversation_id).toBe(conversation?.id);
    expect(recorder.lastEventId ?? 0).toBeGreaterThanOrEqual(event.seq);
    expect(sent.id).not.toBe("");
    await recorder.stop();
});
