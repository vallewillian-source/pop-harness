import * as Haptics from "expo-haptics";
import { hapticsEnabled, replyHaptic } from "./haptics";

const impactAsync = Haptics.impactAsync as jest.Mock;

beforeEach(() => {
    impactAsync.mockClear();
});

describe("reply haptics", () => {
    it("does nothing on the web", async () => {
        expect(hapticsEnabled("web")).toBe(false);
        await replyHaptic("web");
        expect(impactAsync).not.toHaveBeenCalled();
    });

    it("fires a light impact on native platforms", async () => {
        expect(hapticsEnabled("android")).toBe(true);
        expect(hapticsEnabled("ios")).toBe(true);
        await replyHaptic("android");
        expect(impactAsync).toHaveBeenCalledWith(Haptics.ImpactFeedbackStyle.Light);
        await replyHaptic("ios");
        expect(impactAsync).toHaveBeenCalledTimes(2);
    });
});
